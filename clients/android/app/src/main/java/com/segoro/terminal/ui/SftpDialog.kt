package com.segoro.terminal.ui

import android.app.Activity
import android.app.AlertDialog
import android.widget.EditText
import android.widget.LinearLayout
import com.segoro.terminal.session.SftpClient
import com.segoro.terminal.session.SftpEntry

/**
 * Simple neutral-dark SFTP directory browser over the active SSH session.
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
            client.pwd { res ->
                activity.runOnUiThread {
                    val path = res.getOrDefault("/")
                    loadAndShow(activity, client, path, onRequestDownload, onRequestUpload, onToast)
                }
            }
        }
    }

    private fun loadAndShow(
        activity: Activity,
        client: SftpClient,
        currentPath: String,
        onRequestDownload: (entry: SftpEntry, client: SftpClient, currentPath: String) -> Unit,
        onRequestUpload: (remoteDir: String, client: SftpClient) -> Unit,
        onToast: (String) -> Unit
    ) {
        client.listDir(currentPath) { res ->
            activity.runOnUiThread {
                if (activity.isFinishing || activity.isDestroyed) {
                    client.close()
                    return@runOnUiThread
                }
                res.onFailure { err ->
                    onToast("SFTP error: ${err.message}")
                    client.close()
                }.onSuccess { entries ->
                    val rows = ArrayList<String>(entries.size + 1)
                    val hasParent = currentPath != "/" && currentPath.isNotEmpty()
                    if (hasParent) rows.add(".. (Parent directory)")
                    for (e in entries) {
                        val prefix = if (e.isDir) "[dir] " else ""
                        val size = if (e.isDir) "" else " (${formatSize(e.sizeBytes)})"
                        rows.add("$prefix${e.name}$size")
                    }

                    AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
                        .setTitle("SFTP: $currentPath")
                        .setItems(rows.toTypedArray()) { _, which ->
                            if (hasParent && which == 0) {
                                val parent = currentPath.trimEnd('/').substringBeforeLast('/', "").ifEmpty { "/" }
                                loadAndShow(activity, client, parent, onRequestDownload, onRequestUpload, onToast)
                                return@setItems
                            }
                            val entry = entries[if (hasParent) which - 1 else which]
                            if (entry.isDir) {
                                loadAndShow(activity, client, entry.fullPath, onRequestDownload, onRequestUpload, onToast)
                            } else {
                                showFileActions(activity, client, currentPath, entry, onRequestDownload, onRequestUpload, onToast)
                            }
                        }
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
                        .show()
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
        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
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
    }

    private fun showMkdirDialog(
        activity: Activity,
        client: SftpClient,
        currentPath: String,
        onRequestDownload: (entry: SftpEntry, client: SftpClient, currentPath: String) -> Unit,
        onRequestUpload: (remoteDir: String, client: SftpClient) -> Unit,
        onToast: (String) -> Unit
    ) {
        val field = EditText(activity).apply {
            hint = "folder-name"
            isSingleLine = true
        }
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 10), TerminalTheme.dp(activity, 20), 0)
            addView(field)
        }
        AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("New Remote Folder")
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
    }

    private fun formatSize(bytes: Long): String = when {
        bytes < 1024 -> "${bytes}B"
        bytes < 1024 * 1024 -> "${bytes / 1024}KB"
        else -> String.format("%.1fMB", bytes / (1024.0 * 1024.0))
    }
}
