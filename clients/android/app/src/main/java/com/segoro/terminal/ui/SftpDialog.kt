package com.segoro.terminal.ui

import android.app.Activity
import android.app.AlertDialog
import android.graphics.Typeface
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.TextView
import com.segoro.terminal.session.SftpClient
import com.segoro.terminal.session.SftpEntry

/**
 * Neutral-dark SFTP directory browser over the active SSH session with explicit loading,
 * empty, and error-recovery states.
 */
object SftpDialog {
    fun show(
        activity: Activity,
        client: SftpClient,
        startPath: String? = null,
        onRequestDownload: (entry: SftpEntry, client: SftpClient, currentPath: String) -> Unit,
        onRequestUpload: (remoteDir: String, client: SftpClient) -> Unit,
        onToast: (String) -> Unit
    ) {
        if (startPath != null) {
            loadAndShow(activity, client, startPath, onRequestDownload, onRequestUpload, onToast)
        } else {
            val loading = showLoadingDialog(activity, "Opening remote home directory...") { client.close() }
            client.pwd { res ->
                activity.runOnUiThread {
                    if (loading.isShowing) loading.dismiss()
                    if (activity.isFinishing || activity.isDestroyed) {
                        client.close()
                        return@runOnUiThread
                    }
                    val path = res.getOrDefault("/")
                    loadAndShow(activity, client, path, onRequestDownload, onRequestUpload, onToast)
                }
            }
        }
    }

    private fun showLoadingDialog(activity: Activity, message: String, onCancel: () -> Unit): AlertDialog {
        val label = TextView(activity).apply {
            text = message
            setTextColor(TerminalTheme.TEXT_SECONDARY)
            typeface = Typeface.MONOSPACE
            textSize = 13f
            setPadding(
                TerminalTheme.dp(activity, 20),
                TerminalTheme.dp(activity, 14),
                TerminalTheme.dp(activity, 20),
                TerminalTheme.dp(activity, 14)
            )
        }
        val dialog = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("SFTP Files")
            .setView(label)
            .setNegativeButton("Cancel") { _, _ -> onCancel() }
            .setOnCancelListener { onCancel() }
            .show()
        return TerminalTheme.styleDialog(activity, dialog)
    }

    private fun loadAndShow(
        activity: Activity,
        client: SftpClient,
        currentPath: String,
        onRequestDownload: (entry: SftpEntry, client: SftpClient, currentPath: String) -> Unit,
        onRequestUpload: (remoteDir: String, client: SftpClient) -> Unit,
        onToast: (String) -> Unit
    ) {
        val loading = showLoadingDialog(activity, "Loading $currentPath...") { client.close() }
        client.listDir(currentPath) { res ->
            activity.runOnUiThread {
                if (loading.isShowing) loading.dismiss()
                if (activity.isFinishing || activity.isDestroyed) {
                    client.close()
                    return@runOnUiThread
                }
                res.onFailure { err ->
                    val errDialog = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                        .setTitle("Could not open $currentPath")
                        .setMessage(err.message ?: "Remote directory could not be listed.")
                        .setPositiveButton("Retry") { _, _ ->
                            loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
                        }
                        .setNegativeButton("Close") { _, _ -> client.close() }
                        .setOnCancelListener { client.close() }
                        .show()
                    TerminalTheme.styleDialog(activity, errDialog)
                }.onSuccess { entries ->
                    val hasParent = currentPath != "/" && currentPath.isNotEmpty()
                    val builder = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                        .setTitle("SFTP: $currentPath")
                        .setPositiveButton("Upload") { _, _ ->
                            onRequestUpload(currentPath, client)
                        }
                        .setNeutralButton("New Folder") { _, _ ->
                            showMkdirDialog(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
                        }
                        .setNegativeButton("Close") { _, _ ->
                            client.close()
                        }
                        .setOnCancelListener {
                            client.close()
                        }

                    if (entries.isEmpty() && !hasParent) {
                        builder.setMessage("This directory is empty. Tap Upload or New Folder to add files.")
                    } else {
                        val rows = ArrayList<String>(entries.size + 2)
                        if (hasParent) rows.add(".. (Parent directory)")
                        if (entries.isEmpty()) {
                            rows.add("(Empty directory)")
                        } else {
                            for (e in entries) {
                                val prefix = if (e.isDir) "[dir] " else ""
                                val size = if (e.isDir) "" else " (${formatSize(e.sizeBytes)})"
                                rows.add("$prefix${e.name}$size")
                            }
                        }
                        builder.setItems(rows.toTypedArray()) { _, which ->
                            if (hasParent && which == 0) {
                                val parent = currentPath.trimEnd('/').substringBeforeLast('/', "").ifEmpty { "/" }
                                loadAndShow(activity, client, parent, onRequestDownload, onRequestUpload, onToast)
                                return@setItems
                            }
                            if (entries.isEmpty()) {
                                loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
                                return@setItems
                            }
                            val entry = entries[if (hasParent) which - 1 else which]
                            if (entry.isDir) {
                                loadAndShow(activity, client, entry.fullPath, onRequestDownload, onRequestUpload, onToast)
                            } else {
                                showFileActions(activity, client, currentPath, entry, onRequestDownload, onRequestUpload, onToast)
                            }
                        }
                    }

                    TerminalTheme.styleDialog(activity, builder.show())
                }
            }
        }
    }

    private fun showFileActions(
        activity: Activity,
        client: SftpClient,
        currentPath: String,
        entry: SftpEntry,
        onRequestDownload: (entry: SftpEntry, client: SftpClient, currentPath: String) -> Unit,
        onRequestUpload: (remoteDir: String, client: SftpClient) -> Unit,
        onToast: (String) -> Unit
    ) {
        val dialog = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle(entry.name)
            .setItems(arrayOf("Download", "Delete")) { _, act ->
                when (act) {
                    0 -> onRequestDownload(entry, client, currentPath)
                    1 -> client.delete(entry) { res ->
                        activity.runOnUiThread {
                            res.onSuccess {
                                onToast("Deleted ${entry.name}")
                                loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
                            }.onFailure { err ->
                                onToast("Delete failed: ${err.message}")
                                loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
                            }
                        }
                    }
                }
            }
            .setNegativeButton("Back") { _, _ ->
                loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
            }
            .setOnCancelListener {
                loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
            }
            .show()
        TerminalTheme.styleDialog(activity, dialog)
    }

    private fun showMkdirDialog(
        activity: Activity,
        client: SftpClient,
        currentPath: String,
        onRequestDownload: (entry: SftpEntry, client: SftpClient, currentPath: String) -> Unit,
        onRequestUpload: (remoteDir: String, client: SftpClient) -> Unit,
        onToast: (String) -> Unit
    ) {
        val field = TerminalTheme.styleInput(
            activity,
            EditText(activity).apply {
                hint = "folder-name"
                isSingleLine = true
            }
        )
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 12), TerminalTheme.dp(activity, 20), 0)
            addView(field)
        }
        val dialog = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("New remote folder")
            .setView(wrap)
            .setPositiveButton("Create") { _, _ ->
                val name = field.text.toString().trim()
                if (name.isEmpty() || name.contains('/') || name == ".." || name == ".") {
                    onToast("Invalid folder name")
                    loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
                    return@setPositiveButton
                }
                val target = if (currentPath.endsWith("/")) "$currentPath$name" else "$currentPath/$name"
                client.mkdir(target) { res ->
                    activity.runOnUiThread {
                        res.onSuccess { onToast("Created $name") }
                            .onFailure { err -> onToast("mkdir failed: ${err.message}") }
                        loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
                    }
                }
            }
            .setNegativeButton("Cancel") { _, _ ->
                loadAndShow(activity, client, currentPath, onRequestDownload, onRequestUpload, onToast)
            }
            .show()
        TerminalTheme.styleDialog(activity, dialog)
    }

    private fun formatSize(bytes: Long): String = when {
        bytes < 1024 -> "${bytes}B"
        bytes < 1024 * 1024 -> "${bytes / 1024}KB"
        else -> String.format("%.1fMB", bytes / (1024.0 * 1024.0))
    }
}
