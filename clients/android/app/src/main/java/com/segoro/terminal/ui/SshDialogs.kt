package com.segoro.terminal.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import com.segoro.terminal.session.SshTarget
import com.segoro.terminal.session.TerminalSessionManager
import java.util.concurrent.CountDownLatch
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Dialog helpers for SSH quick-connect, TOFU host-key verification, and secret prompts.
 */
object SshDialogs {
    fun showConnectDialog(
        activity: Activity,
        lastTarget: String,
        lastPort: Int,
        onConnect: (target: SshTarget, password: String?, privateKey: String?) -> Unit,
        onError: (message: String) -> Unit
    ) {
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 12), TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 4))
        }

        fun fieldLabel(text: String): TextView = TextView(activity).apply {
            this.text = text
            textSize = 12f
            setTextColor(TerminalTheme.TEXT_META)
            setPadding(0, TerminalTheme.dp(activity, 8), 0, TerminalTheme.dp(activity, 2))
        }

        val targetField = EditText(activity).apply {
            hint = "user@host"
            setText(lastTarget)
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }
        val portField = EditText(activity).apply {
            hint = "22"
            setText(lastPort.toString())
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_NUMBER
        }
        val passwordField = EditText(activity).apply {
            hint = "Leave blank to prompt or use key"
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_PASSWORD
        }
        val keyField = EditText(activity).apply {
            hint = "Optional PEM / OpenSSH key"
            minLines = 2
            maxLines = 4
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        }

        wrap.addView(fieldLabel("Target"))
        wrap.addView(targetField)
        wrap.addView(fieldLabel("Port"))
        wrap.addView(portField)
        wrap.addView(fieldLabel("Password"))
        wrap.addView(passwordField)
        wrap.addView(fieldLabel("Private key (optional)"))
        wrap.addView(keyField)

        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("SSH Connect")
            .setView(wrap)
            .setPositiveButton("Connect") { _, _ ->
                val rawTarget = targetField.text.toString().trim()
                val atIdx = rawTarget.lastIndexOf('@')
                val port = portField.text.toString().trim().toIntOrNull() ?: 22
                if (atIdx <= 0 || atIdx >= rawTarget.length - 1) {
                    onError("Enter target as user@host")
                    return@setPositiveButton
                }
                val user = rawTarget.substring(0, atIdx)
                val host = rawTarget.substring(atIdx + 1)
                TerminalSessionManager.validateTarget(user, host, port)
                    .onSuccess { target ->
                        val pw = passwordField.text.toString().takeIf { it.isNotEmpty() }
                        val key = keyField.text.toString().takeIf { it.isNotBlank() }
                        onConnect(target, pw, key)
                    }
                    .onFailure { err ->
                        onError(err.message ?: "Invalid SSH target")
                    }
            }
            .setNegativeButton("Cancel", null)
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
    ): String? {
        val answer = AtomicReference<String?>(null)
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
            val wrap = LinearLayout(activity).apply {
                orientation = LinearLayout.VERTICAL
                setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 8), TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 4))
                addView(field)
            }
            AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                .setTitle(title)
                .setMessage(prompt)
                .setView(wrap)
                .setCancelable(false)
                .setPositiveButton("Connect") { _, _ ->
                    answer.set(field.text.toString())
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
}
