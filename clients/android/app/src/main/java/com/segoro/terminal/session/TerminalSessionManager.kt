package com.segoro.terminal.session

import com.jcraft.jsch.ChannelShell
import com.jcraft.jsch.JSch
import com.jcraft.jsch.Session
import com.jcraft.jsch.UIKeyboardInteractive
import com.jcraft.jsch.UserInfo
import org.bouncycastle.jce.provider.BouncyCastleProvider
import java.io.File
import java.io.InputStreamReader
import java.io.OutputStream
import java.nio.charset.StandardCharsets
import java.security.Security
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

data class SshTarget(
    val user: String,
    val host: String,
    val port: Int = 22
) {
    fun display(): String = if (port == 22) "$user@$host" else "$user@$host:$port"
}

interface SessionListener {
    fun onTerminalBytes(utf8Chunk: String, isSshStream: Boolean)
    fun onLocalCommandFinished()
    /** [endMessage] explains why the SSH session ended when [connectedSshLabel] is null. */
    fun onStatusChanged(connectedSshLabel: String?, endMessage: String? = null)
    fun onConfirmHostKey(message: String): Boolean
    fun onPromptSecret(title: String, prompt: String): String?
}

/**
 * Manages a persistent local Android shell (/system/bin/sh) and live interactive
 * SSH PTY sessions (Ed25519 / RSA-SHA2 / password / private key) via mwiede/jsch.
 */
class TerminalSessionManager(
    private val appFilesDir: File,
    private val listener: SessionListener
) {
    companion object {
        private const val CONNECT_TIMEOUT_MS = 15_000
        private const val KEEPALIVE_INTERVAL_MS = 30_000
        private const val KEEPALIVE_MAX_COUNT = 6 // tolerate ~3 min without network
        private const val LOCAL_DONE_MARKER = "\u001B]9;SEGORO_DONE\u0007"
        private val VALID_HOST_REGEX = Regex("""^[A-Za-z0-9._:\-\[\]]{1,253}$""")
        private val VALID_USER_REGEX = Regex("""^[A-Za-z0-9._\-]{1,64}$""")

        private val cryptoInitialized = AtomicBoolean(false)

        fun ensureModernCryptoProvider() {
            if (cryptoInitialized.compareAndSet(false, true)) {
                runCatching {
                    Security.removeProvider("BC")
                    Security.addProvider(BouncyCastleProvider())
                }
            }
        }

        fun parseSshCommand(line: String): Result<SshTarget>? {
            val tokens = line.trim().split(Regex("""\s+""")).filter { it.isNotEmpty() }
            if (tokens.isEmpty() || tokens[0] != "ssh") return null

            var port = 22
            var explicitUser: String? = null
            var targetToken: String? = null

            var i = 1
            while (i < tokens.size) {
                val tok = tokens[i]
                when {
                    tok == "-p" -> {
                        val rawPort = tokens.getOrNull(i + 1)
                            ?: return Result.failure(IllegalArgumentException("Missing port after -p"))
                        val parsed = rawPort.toIntOrNull()
                        if (parsed == null || parsed !in 1..65535) {
                            return Result.failure(IllegalArgumentException("Invalid port: $rawPort"))
                        }
                        port = parsed
                        i += 2
                    }
                    tok == "-l" -> {
                        explicitUser = tokens.getOrNull(i + 1)
                            ?: return Result.failure(IllegalArgumentException("Missing username after -l"))
                        i += 2
                    }
                    tok == "-i" || tok == "-o" || tok == "-F" || tok == "-J" -> i += 2
                    tok.startsWith("-") -> i += 1
                    else -> {
                        targetToken = tok
                        i += 1
                    }
                }
            }

            val dest = targetToken
                ?: return Result.failure(IllegalArgumentException("Usage: ssh [-p port] user@host"))

            val user: String
            val host: String
            val atIdx = dest.lastIndexOf('@')
            if (atIdx > 0 && atIdx < dest.length - 1) {
                user = dest.substring(0, atIdx)
                host = dest.substring(atIdx + 1)
            } else if (!explicitUser.isNullOrBlank()) {
                user = explicitUser
                host = dest
            } else {
                return Result.failure(IllegalArgumentException("Specify username: ssh user@$dest"))
            }

            return validateTarget(user, host, port)
        }

        fun validateTarget(user: String, host: String, port: Int): Result<SshTarget> {
            val cleanUser = user.trim()
            val cleanHost = host.trim()
            if (!VALID_USER_REGEX.matches(cleanUser)) {
                return Result.failure(IllegalArgumentException("Invalid username"))
            }
            if (!VALID_HOST_REGEX.matches(cleanHost) || cleanHost.startsWith("-")) {
                return Result.failure(IllegalArgumentException("Invalid host or IP address"))
            }
            if (port !in 1..65535) {
                return Result.failure(IllegalArgumentException("Port must be 1 to 65535"))
            }
            return Result.success(SshTarget(cleanUser, cleanHost, port))
        }
    }

    private val ioExecutor = Executors.newCachedThreadPool()

    @Volatile private var localProcess: Process? = null
    @Volatile private var localIn: OutputStream? = null

    @Volatile private var sshSession: Session? = null
    @Volatile private var sshChannel: ChannelShell? = null
    @Volatile private var sshIn: OutputStream? = null
    @Volatile private var sshLabel: String? = null
    @Volatile private var connecting = false
    @Volatile private var closed = false
    @Volatile private var ptyCols = 52
    @Volatile private var ptyRows = 24

    val isSshConnected: Boolean
        get() = sshChannel?.isConnected == true && sshSession?.isConnected == true

    /** True from the moment a connection is requested until it ends. */
    val isSshActive: Boolean
        get() = connecting || sshSession != null

    fun startLocalShell() {
        stopLocalShell()
        if (closed) return
        ioExecutor.execute {
            try {
                val pb = ProcessBuilder("/system/bin/sh")
                pb.directory(appFilesDir)
                pb.redirectErrorStream(true)
                val env = pb.environment()
                env["HOME"] = appFilesDir.absolutePath
                env["TERM"] = "xterm-256color"

                val proc = pb.start()
                localProcess = proc
                localIn = proc.outputStream
                if (closed) { // Tab closed while the shell was starting
                    stopLocalShell()
                    return@execute
                }

                val reader = proc.inputStream
                val buf = ByteArray(4096)
                val pending = StringBuilder()
                while (true) {
                    val n = reader.read(buf)
                    if (n <= 0) break
                    if (!isSshConnected) {
                        pending.append(String(buf, 0, n, StandardCharsets.UTF_8))
                        var markerIdx = pending.indexOf(LOCAL_DONE_MARKER)
                        while (markerIdx >= 0) {
                            val before = pending.substring(0, markerIdx)
                            pending.delete(0, markerIdx + LOCAL_DONE_MARKER.length)
                            if (before.isNotEmpty()) {
                                val crlf = before.replace("\r\n", "\n").replace("\n", "\r\n")
                                listener.onTerminalBytes(crlf, isSshStream = false)
                            }
                            listener.onLocalCommandFinished()
                            markerIdx = pending.indexOf(LOCAL_DONE_MARKER)
                        }
                        // Flush safe prefix that cannot be part of a split marker
                        val safeLen = (pending.length - LOCAL_DONE_MARKER.length).coerceAtLeast(0)
                        if (safeLen > 0) {
                            val chunk = pending.substring(0, safeLen)
                            pending.delete(0, safeLen)
                            val crlf = chunk.replace("\r\n", "\n").replace("\n", "\r\n")
                            listener.onTerminalBytes(crlf, isSshStream = false)
                        } else if (pending.isNotEmpty() && !LOCAL_DONE_MARKER.startsWith(pending.toString())) {
                            val chunk = pending.toString()
                            pending.setLength(0)
                            val crlf = chunk.replace("\r\n", "\n").replace("\n", "\r\n")
                            listener.onTerminalBytes(crlf, isSshStream = false)
                        }
                    }
                }
            } catch (_: Exception) {
                // Restarted or shut down
            }
        }
    }

    fun executeLocalLine(command: String) {
        if (localProcess == null || localProcess?.isAlive != true) {
            startLocalShell()
        }
        ioExecutor.execute {
            try {
                val out = localIn ?: return@execute
                // Send user command followed by a sentinel line so the UI knows exactly when it finishes
                val payload = "$command\nprintf '\\033]9;SEGORO_DONE\\007'\n"
                out.write(payload.toByteArray(StandardCharsets.UTF_8))
                out.flush()
            } catch (e: Exception) {
                listener.onTerminalBytes("\r\n[local shell error: ${e.message}]\r\n", isSshStream = false)
                startLocalShell()
                listener.onLocalCommandFinished()
            }
        }
    }

    fun interruptLocalShell() {
        startLocalShell()
    }

    fun sendRawToSsh(bytes: ByteArray) {
        if (!isSshConnected) return
        ioExecutor.execute {
            try {
                val out = sshIn ?: return@execute
                out.write(bytes)
                out.flush()
            } catch (e: Exception) {
                listener.onTerminalBytes("\r\n[ssh write error: ${e.message}]\r\n", isSshStream = true)
            }
        }
    }

    fun resizePty(cols: Int, rows: Int) {
        ptyCols = cols.coerceIn(20, 200)
        ptyRows = rows.coerceIn(6, 120)
        val ch = sshChannel ?: return
        if (ch.isConnected) {
            ioExecutor.execute {
                runCatching { ch.setPtySize(ptyCols, ptyRows, 0, 0) }
            }
        }
    }

    fun connectSsh(
        target: SshTarget,
        initialPassword: String? = null,
        privateKeyPem: String? = null,
        privateKeyBytes: ByteArray? = null,
        keyPassphrase: String? = null
    ) {
        if (connecting) {
            privateKeyBytes?.fill(0)
            listener.onTerminalBytes("\r\n[ssh] Connection already in progress.\r\n", isSshStream = false)
            return
        }
        disconnectSsh(silent = true)
        connecting = true
        listener.onTerminalBytes("\r\n[ssh] Connecting to ${target.display()}...\r\n", isSshStream = false)

        ioExecutor.execute {
            var session: Session? = null
            var channel: ChannelShell? = null
            var established = false
            var endReason = "Disconnected from ${target.display()}."
            val keyBytes = privateKeyBytes
                ?: privateKeyPem?.trim()?.takeIf { it.isNotEmpty() }?.toByteArray(StandardCharsets.UTF_8)
            val passBytes = keyPassphrase?.takeIf { it.isNotEmpty() }?.toByteArray(StandardCharsets.UTF_8)
            val initPwBytes = initialPassword?.takeIf { it.isNotEmpty() }?.toByteArray(StandardCharsets.UTF_8)

            try {
                ensureModernCryptoProvider()
                val jsch = JSch()

                val knownHosts = File(appFilesDir, "known_hosts")
                if (!knownHosts.exists()) {
                    knownHosts.createNewFile()
                }
                jsch.setKnownHosts(knownHosts.absolutePath)

                if (keyBytes != null) {
                    jsch.addIdentity("segoro-key", keyBytes, null, passBytes)
                }

                session = jsch.getSession(target.user, target.host, target.port)
                session.setConfig("StrictHostKeyChecking", "ask")
                session.setConfig("PreferredAuthentications", "publickey,keyboard-interactive,password")
                session.setServerAliveInterval(KEEPALIVE_INTERVAL_MS)
                session.setServerAliveCountMax(KEEPALIVE_MAX_COUNT)

                if (initPwBytes != null) {
                    session.setPassword(initPwBytes)
                }

                session.userInfo = object : UserInfo, UIKeyboardInteractive {
                    private var passwordValue: String? = initialPassword

                    override fun getPassword(): String? = passwordValue
                    override fun getPassphrase(): String? = keyPassphrase

                    override fun promptYesNo(message: String): Boolean {
                        return listener.onConfirmHostKey(message)
                    }

                    override fun promptPassphrase(message: String): Boolean = !keyPassphrase.isNullOrEmpty()

                    override fun promptPassword(message: String): Boolean {
                        if (!passwordValue.isNullOrEmpty()) return true
                        val entered = listener.onPromptSecret("SSH Password", message)
                        passwordValue = entered
                        return entered != null
                    }

                    override fun showMessage(message: String) {
                        listener.onTerminalBytes(message.replace("\n", "\r\n") + "\r\n", isSshStream = true)
                    }

                    override fun promptKeyboardInteractive(
                        destination: String?,
                        name: String?,
                        instruction: String?,
                        prompt: Array<String>?,
                        echo: BooleanArray?
                    ): Array<String>? {
                        if (prompt == null || prompt.isEmpty()) return emptyArray()
                        if (prompt.size == 1 && (echo == null || !echo[0]) && !passwordValue.isNullOrEmpty()) {
                            val pw = passwordValue!!
                            passwordValue = null
                            return arrayOf(pw)
                        }
                        val responses = Array(prompt.size) { "" }
                        for (idx in prompt.indices) {
                            val label = prompt[idx].ifBlank { "Authentication" }
                            val answer = listener.onPromptSecret(
                                name?.ifBlank { "SSH Login" } ?: "SSH Login",
                                label
                            ) ?: return null
                            responses[idx] = answer
                        }
                        return responses
                    }
                }

                session.connect(CONNECT_TIMEOUT_MS)

                channel = session.openChannel("shell") as ChannelShell
                channel.setPty(true)
                channel.setPtyType("xterm-256color")
                channel.setPtySize(ptyCols, ptyRows, 0, 0)

                val input = channel.inputStream
                val output = channel.outputStream
                channel.connect(CONNECT_TIMEOUT_MS)

                sshSession = session
                sshChannel = channel
                sshIn = output
                if (closed) throw IllegalStateException("Session closed")
                sshLabel = target.display()
                connecting = false
                established = true
                listener.onStatusChanged(sshLabel)

                // Decoder keeps multi-byte characters intact across read boundaries
                val reader = InputStreamReader(input, StandardCharsets.UTF_8)
                val buf = CharArray(4096)
                while (true) {
                    val n = reader.read(buf)
                    // Stop once the user disconnected so late output can't land on the local prompt
                    if (n < 0 || sshSession !== session) break
                    if (n > 0) listener.onTerminalBytes(String(buf, 0, n), isSshStream = true)
                }
            } catch (e: Exception) {
                val msg = e.message ?: e.javaClass.simpleName
                if (established) {
                    endReason = "Connection to ${target.display()} lost: $msg"
                } else {
                    listener.onTerminalBytes("[ssh] Connection failed: $msg\r\n", isSshStream = false)
                }
            } finally {
                keyBytes?.fill(0)
                passBytes?.fill(0)
                initPwBytes?.fill(0)
                connecting = false
                runCatching { channel?.disconnect() }
                runCatching { session?.disconnect() }
                if (!established) {
                    sshChannel = null
                    sshSession = null
                    sshIn = null
                    listener.onLocalCommandFinished()
                } else if (sshSession === session) {
                    sshChannel = null
                    sshSession = null
                    sshIn = null
                    sshLabel = null
                    listener.onStatusChanged(null, "[ssh] $endReason")
                }
            }
        }
    }

    fun disconnectSsh(silent: Boolean = false) {
        val label = sshLabel
        val ch = sshChannel
        val sess = sshSession
        sshChannel = null
        sshSession = null
        sshIn = null
        sshLabel = null
        if (ch != null || sess != null) {
            // Own thread: shutdown() interrupts ioExecutor before a queued disconnect could finish
            Thread {
                runCatching { ch?.disconnect() }
                runCatching { sess?.disconnect() }
            }.start()
            val message = if (!silent && label != null) "[ssh] Disconnected from $label." else null
            listener.onStatusChanged(null, message)
        }
    }

    private fun stopLocalShell() {
        runCatching { localIn?.close() }
        runCatching { localProcess?.destroy() }
        localIn = null
        localProcess = null
    }

    fun shutdown() {
        closed = true
        disconnectSsh(silent = true)
        stopLocalShell()
        ioExecutor.shutdownNow()
    }
}
