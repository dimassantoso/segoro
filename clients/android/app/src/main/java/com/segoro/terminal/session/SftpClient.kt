package com.segoro.terminal.session

import com.jcraft.jsch.ChannelSftp
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.Executors

data class SftpEntry(
    val name: String,
    val fullPath: String,
    val isDir: Boolean,
    val sizeBytes: Long
)

/**
 * Thread-safe SFTP operations over an active [ChannelSftp] from the connected SSH session.
 * Enforces explicit transfer size caps (100 MB) and rejects NUL bytes in remote paths.
 */
class SftpClient(private val channel: ChannelSftp) {
    companion object {
        const val MAX_TRANSFER_BYTES: Long = 100L * 1024 * 1024
    }

    private val executor = Executors.newSingleThreadExecutor()

    fun pwd(onResult: (Result<String>) -> Unit) {
        executor.execute {
            onResult(runCatching { channel.pwd() ?: "/" })
        }
    }

    fun listDir(path: String, onResult: (Result<List<SftpEntry>>) -> Unit) {
        executor.execute {
            onResult(runCatching {
                val safePath = sanitizePath(path)
                @Suppress("UNCHECKED_CAST")
                val raw = channel.ls(safePath) as? java.util.Vector<ChannelSftp.LsEntry>
                    ?: return@runCatching emptyList()
                val entries = ArrayList<SftpEntry>()
                for (item in raw) {
                    val name = item.filename ?: continue
                    if (name == "." || name == "..") continue
                    val full = if (safePath.endsWith("/")) "$safePath$name" else "$safePath/$name"
                    entries.add(
                        SftpEntry(
                            name = name,
                            fullPath = full,
                            isDir = item.attrs?.isDir == true,
                            sizeBytes = item.attrs?.size ?: 0L
                        )
                    )
                }
                entries.sortedWith(compareByDescending<SftpEntry> { it.isDir }.thenBy { it.name.lowercase() })
            })
        }
    }

    fun downloadToStream(remotePath: String, out: OutputStream, onResult: (Result<Long>) -> Unit) {
        executor.execute {
            onResult(runCatching {
                val safePath = sanitizePath(remotePath)
                var total = 0L
                val buf = ByteArray(16 * 1024)
                channel.get(safePath).use { input ->
                    out.use { dst ->
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            total += n
                            if (total > MAX_TRANSFER_BYTES) {
                                throw IllegalStateException("File exceeds 100 MB transfer cap")
                            }
                            dst.write(buf, 0, n)
                        }
                        dst.flush()
                    }
                }
                total
            })
        }
    }

    fun uploadFromStream(input: InputStream, remotePath: String, onResult: (Result<Long>) -> Unit) {
        executor.execute {
            onResult(runCatching {
                val safePath = sanitizePath(remotePath)
                var total = 0L
                val buf = ByteArray(16 * 1024)
                input.use { src ->
                    channel.put(safePath).use { dst ->
                        while (true) {
                            val n = src.read(buf)
                            if (n < 0) break
                            total += n
                            if (total > MAX_TRANSFER_BYTES) {
                                throw IllegalStateException("File exceeds 100 MB transfer cap")
                            }
                            dst.write(buf, 0, n)
                        }
                        dst.flush()
                    }
                }
                total
            })
        }
    }

    fun mkdir(remotePath: String, onResult: (Result<Unit>) -> Unit) {
        executor.execute {
            onResult(runCatching {
                channel.mkdir(sanitizePath(remotePath))
            })
        }
    }

    fun delete(entry: SftpEntry, onResult: (Result<Unit>) -> Unit) {
        executor.execute {
            onResult(runCatching {
                val safePath = sanitizePath(entry.fullPath)
                if (entry.isDir) channel.rmdir(safePath) else channel.rm(safePath)
            })
        }
    }

    fun close() {
        executor.execute {
            runCatching { channel.disconnect() }
        }
        executor.shutdown()
    }

    private fun sanitizePath(raw: String): String {
        val clean = raw.trim().ifEmpty { "/" }
        require(!clean.contains('\u0000')) { "Invalid remote path" }
        return clean
    }
}
