package com.segoro.terminal.session

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import com.jcraft.jsch.JSch
import com.jcraft.jsch.KeyPair
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.charset.StandardCharsets
import java.util.UUID

data class StoredKeyMeta(
    val id: String,
    val name: String,
    val publicKeyOpenSsh: String,
    val fingerprint: String,
    val createdAtMs: Long,
    val requireBiometric: Boolean = false
)

/**
 * Generates and imports SSH private keys (Ed25519 / PEM / OpenSSH), encrypting key material
 * at rest with an AndroidKeyStore AES-256-GCM master key in app-private storage.
 * Supports optional platform BiometricPrompt gating before decrypting a key.
 */
class KeyStoreManager(context: Context) {
    companion object {
        private const val MASTER_KEY_ALIAS = "segoro_ssh_master_v1"
        private const val PREFS = "segoro_keys_meta"
        private const val KEY_META_JSON = "keys_json"
        private const val MAX_KEYS = 50
        private const val MAX_KEY_BYTES = 32 * 1024
        private const val MAX_NAME_LEN = 40
        private val VALID_ID_REGEX = Regex("""^[A-Za-z0-9_-]{1,64}$""")

        fun authenticateBiometric(
            activity: Activity,
            title: String,
            subtitle: String,
            onSuccess: () -> Unit,
            onError: (String) -> Unit
        ) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val builder = BiometricPrompt.Builder(activity)
                    .setTitle(title)
                    .setSubtitle(subtitle)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                    builder.setAllowedAuthenticators(
                        BiometricManager.Authenticators.BIOMETRIC_STRONG or
                            BiometricManager.Authenticators.BIOMETRIC_WEAK or
                            BiometricManager.Authenticators.DEVICE_CREDENTIAL
                    )
                } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    @Suppress("DEPRECATION")
                    builder.setDeviceCredentialAllowed(true)
                } else {
                    builder.setNegativeButton("Cancel", activity.mainExecutor) { _, _ ->
                        onError("Authentication cancelled")
                    }
                }
                val prompt = builder.build()
                prompt.authenticate(
                    CancellationSignal(),
                    activity.mainExecutor,
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult?) {
                            onSuccess()
                        }

                        override fun onAuthenticationError(errorCode: Int, errString: CharSequence?) {
                            onError(errString?.toString() ?: "Biometric authentication failed")
                        }
                    }
                )
            } else {
                val km = activity.getSystemService(Context.KEYGUARD_SERVICE) as? KeyguardManager
                if (km != null && km.isKeyguardSecure) {
                    onError("Device credential prompt requires Android 9+")
                } else {
                    onSuccess()
                }
            }
        }
    }

    private val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    private val keyFiles = EncryptedFiles(File(context.filesDir, "ssh_keys"), MASTER_KEY_ALIAS)

    fun listKeys(): List<StoredKeyMeta> {
        val raw = prefs.getString(KEY_META_JSON, null) ?: return emptyList()
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return emptyList()
        val out = ArrayList<StoredKeyMeta>(arr.length())
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            val id = obj.optString("id").trim()
            if (!VALID_ID_REGEX.matches(id)) continue
            if (!keyFiles.exists(id)) continue
            out.add(
                StoredKeyMeta(
                    id = id,
                    name = obj.optString("name").trim().ifEmpty { "SSH Key" }.take(MAX_NAME_LEN),
                    publicKeyOpenSsh = obj.optString("publicKey"),
                    fingerprint = obj.optString("fingerprint"),
                    createdAtMs = obj.optLong("createdAtMs", 0L),
                    requireBiometric = obj.optBoolean("requireBiometric", false)
                )
            )
        }
        return out
    }

    fun findMeta(id: String): StoredKeyMeta? = listKeys().firstOrNull { it.id == id }

    fun setRequireBiometric(id: String, required: Boolean) {
        val updated = listKeys().map { if (it.id == id) it.copy(requireBiometric = required) else it }
        saveMeta(updated)
    }

    fun generateEd25519(name: String, requireBiometric: Boolean = false): Result<StoredKeyMeta> {
        val cleanName = name.trim().ifEmpty { "segoro-ed25519" }.take(MAX_NAME_LEN)
        if (listKeys().size >= MAX_KEYS) {
            return Result.failure(IllegalStateException("Key limit ($MAX_KEYS) reached"))
        }

        var keyPair: KeyPair? = null
        var privateBytes: ByteArray? = null
        return try {
            TerminalSessionManager.ensureModernCryptoProvider()
            val jsch = JSch()
            keyPair = KeyPair.genKeyPair(jsch, KeyPair.ED25519)

            val privOut = ByteArrayOutputStream()
            keyPair.writePrivateKey(privOut)
            privateBytes = privOut.toByteArray()

            val pubOut = ByteArrayOutputStream()
            val safeComment = cleanName.replace(Regex("""\s+"""), "_")
            keyPair.writePublicKey(pubOut, safeComment)
            val publicKey = String(pubOut.toByteArray(), StandardCharsets.UTF_8).trim()
            val fingerprint = runCatching { keyPair.fingerPrint ?: "" }.getOrDefault("")

            val id = UUID.randomUUID().toString()
            keyFiles.write(id, privateBytes)

            val meta = StoredKeyMeta(
                id = id,
                name = cleanName,
                publicKeyOpenSsh = publicKey,
                fingerprint = fingerprint,
                createdAtMs = System.currentTimeMillis(),
                requireBiometric = requireBiometric
            )
            val updated = listKeys().toMutableList().apply { add(0, meta) }
            saveMeta(updated)
            Result.success(meta)
        } catch (e: Exception) {
            Result.failure(e)
        } finally {
            privateBytes?.fill(0)
            runCatching { keyPair?.dispose() }
        }
    }

    fun importPrivateKey(name: String, rawKeyBytes: ByteArray, requireBiometric: Boolean = false): Result<StoredKeyMeta> {
        var keyPair: KeyPair? = null
        var validationCopy: ByteArray? = null
        return try {
            if (rawKeyBytes.isEmpty() || rawKeyBytes.size > MAX_KEY_BYTES) {
                return Result.failure(IllegalArgumentException("Key must be between 1 byte and 32 KB"))
            }
            if (listKeys().size >= MAX_KEYS) {
                return Result.failure(IllegalStateException("Key limit ($MAX_KEYS) reached"))
            }
            val cleanName = name.trim().ifEmpty { "imported-key" }.take(MAX_NAME_LEN)

            TerminalSessionManager.ensureModernCryptoProvider()
            val jsch = JSch()
            validationCopy = rawKeyBytes.copyOf()
            keyPair = KeyPair.load(jsch, validationCopy, null)
            val publicKey = if (!keyPair.isEncrypted) {
                val pubOut = ByteArrayOutputStream()
                runCatching {
                    keyPair.writePublicKey(pubOut, cleanName.replace(Regex("""\s+"""), "_"))
                    String(pubOut.toByteArray(), StandardCharsets.UTF_8).trim()
                }.getOrDefault("")
            } else {
                ""
            }
            val fingerprint = if (!keyPair.isEncrypted) {
                runCatching { keyPair.fingerPrint ?: "" }.getOrDefault("")
            } else {
                "passphrase-protected"
            }

            val id = UUID.randomUUID().toString()
            keyFiles.write(id, rawKeyBytes)

            val meta = StoredKeyMeta(
                id = id,
                name = cleanName,
                publicKeyOpenSsh = publicKey,
                fingerprint = fingerprint,
                createdAtMs = System.currentTimeMillis(),
                requireBiometric = requireBiometric
            )
            val updated = listKeys().toMutableList().apply { add(0, meta) }
            saveMeta(updated)
            Result.success(meta)
        } catch (e: Exception) {
            Result.failure(IllegalArgumentException("Invalid SSH private key: ${e.message ?: "unrecognized format"}"))
        } finally {
            validationCopy?.fill(0)
            rawKeyBytes.fill(0)
            runCatching { keyPair?.dispose() }
        }
    }

    /**
     * Decrypts a stored key into a fresh ByteArray. Callers MUST zero the returned array in `finally`.
     */
    fun decryptKeyBytes(id: String): ByteArray? =
        if (VALID_ID_REGEX.matches(id)) keyFiles.read(id) else null

    fun deleteKey(id: String) {
        if (VALID_ID_REGEX.matches(id)) keyFiles.delete(id)
        val updated = listKeys().filterNot { it.id == id }
        saveMeta(updated)
    }

    private fun saveMeta(keys: List<StoredKeyMeta>) {
        val arr = JSONArray()
        for (k in keys) {
            arr.put(
                JSONObject()
                    .put("id", k.id)
                    .put("name", k.name)
                    .put("publicKey", k.publicKeyOpenSsh)
                    .put("fingerprint", k.fingerprint)
                    .put("createdAtMs", k.createdAtMs)
                    .put("requireBiometric", k.requireBiometric)
            )
        }
        prefs.edit().putString(KEY_META_JSON, arr.toString()).apply()
    }
}
