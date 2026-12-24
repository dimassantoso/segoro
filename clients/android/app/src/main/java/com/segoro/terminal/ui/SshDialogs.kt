package com.segoro.terminal.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.widget.ArrayAdapter
import android.widget.CheckBox
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Spinner
import android.widget.TextView
import com.segoro.terminal.core.NativeBridge
import com.segoro.terminal.session.HostStore
import com.segoro.terminal.session.KeyStoreManager
import com.segoro.terminal.session.LocalForward
import com.segoro.terminal.session.SavedHost
import com.segoro.terminal.session.SavedSnippet
import com.segoro.terminal.session.SnippetStore
import com.segoro.terminal.session.SshTarget
import com.segoro.terminal.session.TerminalSessionManager
import com.segoro.terminal.session.TypedPassword
import java.nio.charset.StandardCharsets
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

data class SshConnectRequest(
    val target: SshTarget,
    val password: String?,
    val keyId: String?,
    val inlineKey: String?,
    val jumpHostId: String?,
    val localForwards: List<LocalForward>,
    val autoReconnect: Boolean,
    val savePassword: Boolean = false
)

/**
 * Dialog helpers for SSH saved hosts, jump hosts, port forwards, config import,
 * encrypted key management, snippets, TOFU host-key verification, and secret prompts.
 */
object SshDialogs {

    fun showSshHubDialog(
        activity: Activity,
        hostStore: HostStore,
        keyStore: KeyStoreManager,
        lastTarget: String,
        lastPort: Int,
        onConnect: (SshConnectRequest) -> Unit,
        onCopyPublicKey: (publicKey: String, keyName: String) -> Unit,
        onToast: (message: String) -> Unit,
        onError: (message: String) -> Unit
    ) {
        val hosts = hostStore.list()
        if (hosts.isEmpty()) {
            showConnectDialog(
                activity = activity,
                hostStore = hostStore,
                keyStore = keyStore,
                lastTarget = lastTarget,
                lastPort = lastPort,
                editingHost = null,
                onConnect = onConnect,
                onOpenKeys = { showKeyManagerDialog(activity, keyStore, hostStore, onCopyPublicKey, onToast) },
                onImportConfig = { showImportConfigDialog(activity, hostStore, onToast) },
                onError = onError
            )
            return
        }

        val labels = hosts.map { h ->
            val tags = buildString {
                if (h.keyId != null) append(" [key]")
                if (hostStore.passwords.has(h.toTarget())) append(" [password]")
                if (h.jumpHostId != null) append(" [jump]")
                if (h.localForwards.isNotEmpty()) append(" [-L]")
            }
            if (h.label == h.subtitle()) "${h.label}$tags" else "${h.label} (${h.subtitle()})$tags"
        }.toTypedArray()

        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("SSH Hosts")
            .setItems(labels) { _, which ->
                val selected = hosts[which]
                onConnect(
                    SshConnectRequest(
                        target = selected.toTarget(),
                        password = null,
                        keyId = selected.keyId,
                        inlineKey = null,
                        jumpHostId = selected.jumpHostId,
                        localForwards = selected.localForwards,
                        autoReconnect = selected.autoReconnect
                    )
                )
            }
            .setPositiveButton("New") { _, _ ->
                showConnectDialog(
                    activity = activity,
                    hostStore = hostStore,
                    keyStore = keyStore,
                    lastTarget = lastTarget,
                    lastPort = lastPort,
                    editingHost = null,
                    onConnect = onConnect,
                    onOpenKeys = { showKeyManagerDialog(activity, keyStore, hostStore, onCopyPublicKey, onToast) },
                    onImportConfig = { showImportConfigDialog(activity, hostStore, onToast) },
                    onError = onError
                )
            }
            .setNeutralButton("SSH Keys") { _, _ ->
                showKeyManagerDialog(activity, keyStore, hostStore, onCopyPublicKey, onToast)
            }
            .setNegativeButton("Manage") { _, _ ->
                showManageHostsDialog(
                    activity, hostStore, keyStore, hosts, lastTarget, lastPort,
                    onConnect, onCopyPublicKey, onToast, onError
                )
            }
            .show()
    }

    private fun showManageHostsDialog(
        activity: Activity,
        hostStore: HostStore,
        keyStore: KeyStoreManager,
        hosts: List<SavedHost>,
        lastTarget: String,
        lastPort: Int,
        onConnect: (SshConnectRequest) -> Unit,
        onCopyPublicKey: (publicKey: String, keyName: String) -> Unit,
        onToast: (message: String) -> Unit,
        onError: (message: String) -> Unit
    ) {
        val labels = hosts.map { "${it.label} (${it.subtitle()})" }.toTypedArray()
        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Manage Saved Hosts")
            .setItems(labels) { _, which ->
                val h = hosts[which]
                val actions = ArrayList<String>().apply {
                    add("Edit host")
                    if (hostStore.passwords.has(h.toTarget())) add("Forget password")
                    add("Delete host")
                }
                AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                    .setTitle(h.label)
                    .setItems(actions.toTypedArray()) { _, act ->
                        when (actions[act]) {
                            "Edit host" -> showConnectDialog(
                                activity = activity,
                                hostStore = hostStore,
                                keyStore = keyStore,
                                lastTarget = "${h.user}@${h.host}",
                                lastPort = h.port,
                                editingHost = h,
                                onConnect = onConnect,
                                onOpenKeys = { showKeyManagerDialog(activity, keyStore, hostStore, onCopyPublicKey, onToast) },
                                onImportConfig = { showImportConfigDialog(activity, hostStore, onToast) },
                                onError = onError
                            )
                            "Forget password" -> {
                                hostStore.passwords.delete(h.toTarget())
                                onToast("Forgot the password for ${h.label}")
                            }
                            else -> {
                                hostStore.delete(h.id)
                                onToast("Removed ${h.label}")
                            }
                        }
                    }
                    .show()
            }
            .setPositiveButton("Import Config") { _, _ ->
                showImportConfigDialog(activity, hostStore, onToast)
            }
            .setNegativeButton("Close", null)
            .show()
    }

    fun showImportConfigDialog(
        activity: Activity,
        hostStore: HostStore,
        onToast: (String) -> Unit
    ) {
        val field = EditText(activity).apply {
            hint = "Paste ~/.ssh/config contents"
            minLines = 6
            maxLines = 12
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 10), TerminalTheme.dp(activity, 20), 0)
            addView(field)
        }
        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Import ~/.ssh/config")
            .setView(wrap)
            .setPositiveButton("Import") { _, _ ->
                val raw = field.text.toString()
                val parsedJson = NativeBridge.parseSshConfigJson(raw)
                if (parsedJson.isNullOrBlank()) {
                    onToast("No hosts found in config")
                } else {
                    val count = hostStore.importFromSshConfigJson(parsedJson)
                    onToast(if (count == 1) "Imported 1 host" else "Imported $count hosts")
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    fun showConnectDialog(
        activity: Activity,
        hostStore: HostStore,
        keyStore: KeyStoreManager,
        lastTarget: String,
        lastPort: Int,
        editingHost: SavedHost? = null,
        onConnect: (SshConnectRequest) -> Unit,
        onOpenKeys: (() -> Unit)? = null,
        onImportConfig: (() -> Unit)? = null,
        onError: (message: String) -> Unit
    ) {
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(
                TerminalTheme.dp(activity, 20),
                TerminalTheme.dp(activity, 12),
                TerminalTheme.dp(activity, 20),
                TerminalTheme.dp(activity, 4)
            )
        }

        fun fieldLabel(text: String): TextView = TextView(activity).apply {
            this.text = text
            textSize = 12f
            setTextColor(TerminalTheme.TEXT_META)
            setPadding(0, TerminalTheme.dp(activity, 8), 0, TerminalTheme.dp(activity, 2))
        }

        val targetField = EditText(activity).apply {
            hint = "user@host"
            setText(editingHost?.let { "${it.user}@${it.host}" } ?: lastTarget)
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val portField = EditText(activity).apply {
            hint = "22"
            setText((editingHost?.port ?: lastPort).toString())
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_NUMBER
        }
        val labelField = EditText(activity).apply {
            hint = "Optional bookmark name"
            setText(editingHost?.label ?: "")
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT
        }
        val forwardsField = EditText(activity).apply {
            hint = "e.g. 8080:127.0.0.1:80"
            setText(editingHost?.localForwards?.joinToString(", ") { it.specString() } ?: "")
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val saveCheck = CheckBox(activity).apply {
            text = "Save host"
            isChecked = editingHost != null
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            textSize = 12f
        }
        val autoReconnectCheck = CheckBox(activity).apply {
            text = "Auto-reconnect on network recovery (key or saved password)"
            isChecked = editingHost?.autoReconnect ?: true
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            textSize = 12f
        }

        val storedKeys = keyStore.listKeys()
        val keyNames = ArrayList<String>(storedKeys.size + 1).apply {
            add("None (password or inline key)")
            storedKeys.forEach { k ->
                add(if (k.requireBiometric) "${k.name} [bio]" else k.name)
            }
        }
        val keySpinner = Spinner(activity).apply {
            adapter = ArrayAdapter(activity, android.R.layout.simple_spinner_dropdown_item, keyNames)
            val preIdx = editingHost?.keyId?.let { id -> storedKeys.indexOfFirst { it.id == id } } ?: -1
            if (preIdx >= 0) setSelection(preIdx + 1)
        }

        val otherHosts = hostStore.list().filter { it.id != editingHost?.id }
        val jumpNames = ArrayList<String>(otherHosts.size + 1).apply {
            add("None (direct connection)")
            otherHosts.forEach { add("${it.label} (${it.subtitle()})") }
        }
        val jumpSpinner = Spinner(activity).apply {
            adapter = ArrayAdapter(activity, android.R.layout.simple_spinner_dropdown_item, jumpNames)
            val preIdx = editingHost?.jumpHostId?.let { id -> otherHosts.indexOfFirst { it.id == id } } ?: -1
            if (preIdx >= 0) setSelection(preIdx + 1)
        }

        val hasSavedPassword = editingHost != null && hostStore.passwords.has(editingHost.toTarget())
        val passwordField = EditText(activity).apply {
            hint = if (hasSavedPassword) "Saved. Leave blank to keep it" else "Leave blank to prompt or use key"
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        }
        val keyField = EditText(activity).apply {
            hint = "Optional one-time PEM / OpenSSH key"
            minLines = 2
            maxLines = 4
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }

        wrap.addView(fieldLabel("Target"))
        wrap.addView(targetField)
        wrap.addView(fieldLabel("Port"))
        wrap.addView(portField)
        wrap.addView(fieldLabel("Stored SSH Key"))
        wrap.addView(keySpinner)
        wrap.addView(fieldLabel("Jump Host (ProxyJump, optional)"))
        wrap.addView(jumpSpinner)
        wrap.addView(fieldLabel("Local Forwards (-L, 127.0.0.1 only)"))
        wrap.addView(forwardsField)
        wrap.addView(fieldLabel("Bookmark Label"))
        wrap.addView(labelField)
        wrap.addView(saveCheck)
        wrap.addView(autoReconnectCheck)
        wrap.addView(fieldLabel("Password"))
        wrap.addView(passwordField)
        val savePasswordCheck = savePasswordCheck(activity, checked = hasSavedPassword)
        wrap.addView(savePasswordCheck)
        wrap.addView(fieldLabel("Inline private key (optional)"))
        wrap.addView(keyField)

        val scroll = ScrollView(activity).apply { addView(wrap) }

        val builder = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle(if (editingHost != null) "Edit SSH Host" else "SSH Connect")
            .setView(scroll)
            .setPositiveButton(if (editingHost != null) "Save & Connect" else "Connect") { _, _ ->
                val rawTarget = targetField.text.toString().trim()
                val atIdx = rawTarget.lastIndexOf('@')
                val port = portField.text.toString().trim().toIntOrNull() ?: 22
                if (atIdx <= 0 || atIdx >= rawTarget.length - 1) {
                    onError("Enter target as user@host")
                    return@setPositiveButton
                }
                val forwards = HostStore.parseLocalForwardsInput(forwardsField.text.toString())
                    .getOrElse { err ->
                        onError(err.message ?: "Invalid local forward rule")
                        return@setPositiveButton
                    }
                val user = rawTarget.substring(0, atIdx)
                val host = rawTarget.substring(atIdx + 1)
                TerminalSessionManager.validateTarget(user, host, port)
                    .onSuccess { target ->
                        val selectedKeyId = keySpinner.selectedItemPosition
                            .takeIf { it > 0 && it - 1 < storedKeys.size }
                            ?.let { storedKeys[it - 1].id }
                        val selectedJumpId = jumpSpinner.selectedItemPosition
                            .takeIf { it > 0 && it - 1 < otherHosts.size }
                            ?.let { otherHosts[it - 1].id }
                        val autoRecon = autoReconnectCheck.isChecked
                        val bookmarkLabel = labelField.text.toString().trim()
                        if (saveCheck.isChecked || bookmarkLabel.isNotEmpty() || editingHost != null) {
                            hostStore.upsert(
                                label = bookmarkLabel,
                                user = target.user,
                                host = target.host,
                                port = target.port,
                                keyId = selectedKeyId,
                                jumpHostId = selectedJumpId,
                                localForwards = forwards,
                                autoReconnect = autoRecon,
                                existingId = editingHost?.id
                            )
                        }
                        if (hasSavedPassword && !savePasswordCheck.isChecked) hostStore.passwords.delete(target)
                        val pw = passwordField.text.toString().takeIf { it.isNotEmpty() }
                        val inlineKey = keyField.text.toString().takeIf { it.isNotBlank() }
                        passwordField.setText("")
                        keyField.setText("")
                        onConnect(
                            SshConnectRequest(
                                target = target,
                                password = pw,
                                keyId = selectedKeyId,
                                inlineKey = inlineKey,
                                jumpHostId = selectedJumpId,
                                localForwards = forwards,
                                autoReconnect = autoRecon,
                                savePassword = savePasswordCheck.isChecked
                            )
                        )
                    }
                    .onFailure { err ->
                        onError(err.message ?: "Invalid SSH target")
                    }
            }
            .setNegativeButton("Cancel", null)

        if (onOpenKeys != null) {
            builder.setNeutralButton("SSH Keys") { _, _ -> onOpenKeys() }
        } else if (onImportConfig != null) {
            builder.setNeutralButton("Import Config") { _, _ -> onImportConfig() }
        }
        builder.show()
    }

    fun showKeyManagerDialog(
        activity: Activity,
        keyStore: KeyStoreManager,
        hostStore: HostStore,
        onCopyPublicKey: (publicKey: String, keyName: String) -> Unit,
        onToast: (message: String) -> Unit
    ) {
        val keys = keyStore.listKeys()
        val items = if (keys.isEmpty()) {
            arrayOf("No SSH keys stored yet")
        } else {
            keys.map { k ->
                val bioTag = if (k.requireBiometric) " [bio]" else ""
                val fp = k.fingerprint.takeIf { it.isNotBlank() }?.let { " ($it)" } ?: ""
                "${k.name}$bioTag$fp"
            }.toTypedArray()
        }

        val builder = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("SSH Keys (Keystore Encrypted)")
            .setPositiveButton("Generate Ed25519") { _, _ ->
                showGenerateKeyDialog(activity, keyStore, onCopyPublicKey, onToast)
            }
            .setNeutralButton("Import PEM") { _, _ ->
                showImportKeyDialog(activity, keyStore, onToast)
            }
            .setNegativeButton("Close", null)

        if (keys.isEmpty()) {
            builder.setMessage("Generate an Ed25519 key or import an existing PEM / OpenSSH key. Private keys are encrypted with Android Keystore AES-256-GCM.")
        } else {
            builder.setItems(items) { _, which ->
                val key = keys[which]
                val bioLabel = if (key.requireBiometric) "Disable biometric lock" else "Require biometric lock"
                val actions = ArrayList<String>().apply {
                    if (key.publicKeyOpenSsh.isNotBlank()) add("Copy public key")
                    add(bioLabel)
                    add("Delete key")
                }
                AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                    .setTitle(key.name)
                    .setItems(actions.toTypedArray()) { _, act ->
                        val choice = actions[act]
                        when (choice) {
                            "Copy public key" -> onCopyPublicKey(key.publicKeyOpenSsh, key.name)
                            bioLabel -> {
                                keyStore.setRequireBiometric(key.id, !key.requireBiometric)
                                onToast(if (!key.requireBiometric) "Biometric lock enabled" else "Biometric lock disabled")
                            }
                            else -> {
                                keyStore.deleteKey(key.id)
                                hostStore.clearKeyReferences(key.id)
                                onToast("Deleted key ${key.name}")
                            }
                        }
                    }
                    .show()
            }
        }
        builder.show()
    }

    fun showSnippetsDialog(
        activity: Activity,
        snippetStore: SnippetStore,
        onRunSnippet: (SavedSnippet) -> Unit,
        onToast: (String) -> Unit
    ) {
        val snippets = snippetStore.list()
        val labels = snippets.map { "${it.label}: ${it.command}" }.toTypedArray()

        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Snippets")
            .setItems(labels) { _, which ->
                onRunSnippet(snippets[which])
            }
            .setPositiveButton("Add") { _, _ ->
                showEditSnippetDialog(activity, snippetStore, null, onToast)
            }
            .setNeutralButton("Manage") { _, _ ->
                val items = snippets.map { it.label }.toTypedArray()
                AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                    .setTitle("Manage Snippets")
                    .setItems(items) { _, idx ->
                        val s = snippets[idx]
                        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                            .setTitle(s.label)
                            .setItems(arrayOf("Edit", "Delete")) { _, act ->
                                if (act == 0) {
                                    showEditSnippetDialog(activity, snippetStore, s, onToast)
                                } else {
                                    snippetStore.delete(s.id)
                                    onToast("Removed ${s.label}")
                                }
                            }
                            .show()
                    }
                    .setNegativeButton("Close", null)
                    .show()
            }
            .setNegativeButton("Close", null)
            .show()
    }

    private fun showEditSnippetDialog(
        activity: Activity,
        snippetStore: SnippetStore,
        editing: SavedSnippet?,
        onToast: (String) -> Unit
    ) {
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 10), TerminalTheme.dp(activity, 20), 0)
        }
        val labelField = EditText(activity).apply {
            hint = "Label"
            setText(editing?.label ?: "")
            isSingleLine = true
        }
        val cmdField = EditText(activity).apply {
            hint = "Command"
            setText(editing?.command ?: "")
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val enterCheck = CheckBox(activity).apply {
            text = "Send Enter after command"
            isChecked = editing?.sendEnter ?: true
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            textSize = 12f
        }
        wrap.addView(labelField)
        wrap.addView(cmdField)
        wrap.addView(enterCheck)

        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle(if (editing == null) "New Snippet" else "Edit Snippet")
            .setView(wrap)
            .setPositiveButton("Save") { _, _ ->
                snippetStore.upsert(
                    label = labelField.text.toString(),
                    command = cmdField.text.toString(),
                    sendEnter = enterCheck.isChecked,
                    existingId = editing?.id
                ).onSuccess {
                    onToast("Saved snippet ${it.label}")
                }.onFailure { err ->
                    onToast(err.message ?: "Save failed")
                }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showGenerateKeyDialog(
        activity: Activity,
        keyStore: KeyStoreManager,
        onCopyPublicKey: (publicKey: String, keyName: String) -> Unit,
        onToast: (message: String) -> Unit
    ) {
        val nameField = EditText(activity).apply {
            hint = "segoro-phone"
            setText("segoro-ed25519")
            isSingleLine = true
        }
        val bioCheck = CheckBox(activity).apply {
            text = "Require biometric / device unlock"
            isChecked = false
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            textSize = 12f
        }
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 10), TerminalTheme.dp(activity, 20), 0)
            addView(nameField)
            addView(bioCheck)
        }
        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Generate Ed25519 Key")
            .setView(wrap)
            .setPositiveButton("Generate") { _, _ ->
                val name = nameField.text.toString().trim()
                keyStore.generateEd25519(name, requireBiometric = bioCheck.isChecked)
                    .onSuccess { meta ->
                        onCopyPublicKey(meta.publicKeyOpenSsh, meta.name)
                    }
                    .onFailure { err ->
                        onToast("Key generation failed: ${err.message}")
                    }
            }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun showImportKeyDialog(
        activity: Activity,
        keyStore: KeyStoreManager,
        onToast: (message: String) -> Unit
    ) {
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 10), TerminalTheme.dp(activity, 20), 0)
        }
        val nameField = EditText(activity).apply {
            hint = "Key name"
            isSingleLine = true
        }
        val pemField = EditText(activity).apply {
            hint = "Paste PEM or OpenSSH private key"
            minLines = 4
            maxLines = 8
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val bioCheck = CheckBox(activity).apply {
            text = "Require biometric / device unlock"
            isChecked = false
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            textSize = 12f
        }
        wrap.addView(nameField)
        wrap.addView(pemField)
        wrap.addView(bioCheck)

        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Import SSH Private Key")
            .setView(wrap)
            .setPositiveButton("Import") { _, _ ->
                val name = nameField.text.toString().trim()
                val rawBytes = pemField.text.toString().trim().toByteArray(StandardCharsets.UTF_8)
                pemField.setText("")
                keyStore.importPrivateKey(name, rawBytes, requireBiometric = bioCheck.isChecked)
                    .onSuccess { meta ->
                        onToast("Imported key ${meta.name}")
                    }
                    .onFailure { err ->
                        onToast(err.message ?: "Import failed")
                    }
            }
            .setNegativeButton("Cancel") { _, _ ->
                pemField.setText("")
            }
            .show()
    }

    fun confirmHostKeyBlocking(
        activity: Activity,
        isCancelled: () -> Boolean,
        message: String
    ): Boolean {
        val result = AtomicBoolean(false)
        val latch = CountDownLatch(1)
        activity.runOnUiThread {
            if (isCancelled() || activity.isFinishing || activity.isDestroyed) {
                latch.countDown()
                return@runOnUiThread
            }
            AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle("Verify SSH Host Key")
                .setMessage(message)
                .setCancelable(false)
                .setPositiveButton("Trust") { _, _ ->
                    result.set(true)
                    latch.countDown()
                }
                .setNegativeButton("Cancel") { _, _ ->
                    result.set(false)
                    latch.countDown()
                }
                .show()
        }
        runCatching { latch.await() }
        return result.get()
    }

    fun promptSecretBlocking(
        activity: Activity,
        isCancelled: () -> Boolean,
        title: String,
        prompt: String
    ): String? = promptBlocking(activity, isCancelled, title, prompt, saveChecked = null)?.value

    /** Like [promptSecretBlocking], with a box to save the password. */
    fun promptPasswordBlocking(
        activity: Activity,
        isCancelled: () -> Boolean,
        prompt: String,
        saveChecked: Boolean
    ): TypedPassword? = promptBlocking(activity, isCancelled, "SSH Password", prompt, saveChecked)

    private fun promptBlocking(
        activity: Activity,
        isCancelled: () -> Boolean,
        title: String,
        prompt: String,
        saveChecked: Boolean?
    ): TypedPassword? {
        val answer = AtomicReference<TypedPassword?>(null)
        val latch = CountDownLatch(1)
        activity.runOnUiThread {
            if (isCancelled() || activity.isFinishing || activity.isDestroyed) {
                latch.countDown()
                return@runOnUiThread
            }
            val field = EditText(activity).apply {
                isSingleLine = true
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
                hint = "Password"
            }
            val saveCheck = saveChecked?.let { savePasswordCheck(activity, it) }
            val wrap = LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 8), TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 4))
                addView(field)
                if (saveCheck != null) addView(saveCheck)
            }
            AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(title)
                .setMessage(prompt)
                .setView(wrap)
                .setCancelable(false)
                .setPositiveButton("Connect") { _, _ ->
                    answer.set(TypedPassword(field.text.toString(), saveCheck?.isChecked == true))
                    latch.countDown()
                }
                .setNegativeButton("Cancel") { _, _ ->
                    answer.set(null)
                    latch.countDown()
                }
                .show()
        }
        runCatching { latch.await() }
        return answer.get()
    }

    private fun savePasswordCheck(activity: Activity, checked: Boolean) = CheckBox(activity).apply {
        text = "Save password (encrypted on this phone)"
        isChecked = checked
        setTextColor(TerminalTheme.TEXT_SECONDARY)
        textSize = 12f
    }
}
