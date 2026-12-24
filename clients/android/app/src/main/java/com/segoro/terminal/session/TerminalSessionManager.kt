package com.segoro.terminal.session

import com.jcraft.jsch.ChannelSftp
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

data class JumpHopConfig(
    val target: SshTarget,
    val privateKeyBytes: ByteArray? = null,
    val password: String? = null
)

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
    fun onPromptPassword(target: SshTarget): String?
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
        private const val KEEPALIVE_BACKGROUND_MS = 120_000
        private const val KEEPALIVE_MAX_COUNT = 6 // tolerate ~3 min without network on screen
        // Printed after each local command, followed by the working directory and BEL.
        private const val LOCAL_DONE_MARKER = "\u001B]9;SEGORO_DONE;"
        private val VALID_HOST_REGEX = Regex("""^[A-Za-z0-9._:\-\[\]]{1,253}$""")
        private val VALID_USER_REGEX = Regex("""^[A-Za-z0-9._\-]{1,64}$""")

        private val ONE_TIME_WORDS = listOf("one-time", "one time", "otp", "code", "token", "new password")

        private val cryptoInitialized = AtomicBoolean(false)

        fun ensureModernCryptoProvider() {
            if (cryptoInitialized.compareAndSet(false, true)) {
                runCatching {
                    Security.removeProvider("BC")
                    Security.addProvider(BouncyCastleProvider())
                }
            }
        }

        /** True for `Password:` prompts, but not for one-time codes, which must not be saved. */
        fun isPasswordPrompt(label: String): Boolean =
            label.contains("password", ignoreCase = true) && !isOneTimePrompt(label)

        private fun isOneTimePrompt(label: String): Boolean =
            ONE_TIME_WORDS.any { label.contains(it, ignoreCase = true) }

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

    val homeDir: File get() = appFilesDir

    /** Working directory of the local shell after its last command. */
    @Volatile var localDir: File = appFilesDir

    /** Program the local shell is running now, or null at the prompt. */
    @Volatile var runningCommand: String? = null
        private set

    @Volatile private var sshJumpSession: Session? = null
    @Volatile private var sshSession: Session? = null
    @Volatile private var sshChannel: ChannelShell? = null
    @Volatile private var sshIn: OutputStream? = null
    @Volatile private var sshLabel: String? = null
    @Volatile private var connecting = false
    @Volatile private var closed = false
    @Volatile private var inBackground = false
    @Volatile private var ptyCols = 52
    @Volatile private var ptyRows = 24

    /** True when the last connection broke, not when it was ended on purpose. */
    @Volatile var wasDropped = false
        private set

    val isSshConnected: Boolean
        get() = sshChannel?.isConnected == true && sshSession?.isConnected == true

    /** True from the moment a connection is requested until it ends. */
    val isSshActive: Boolean
        get() = connecting || sshSession != null

    fun startLocalShell() {
        stopLocalShell()
        runningCommand = null
        if (closed) return
        ioExecutor.execute {
            try {
                val pb = ProcessBuilder("/system/bin/sh")
                pb.directory(localDir.takeIf { it.isDirectory && it.canExecute() } ?: appFilesDir)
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
                            val dirStart = markerIdx + LOCAL_DONE_MARKER.length
                            val markerEnd = pending.indexOf("\u0007", dirStart)
                            if (markerEnd < 0) break // The rest of the marker is still on its way
                            val before = pending.substring(0, markerIdx)
                            localDir = File(pending.substring(dirStart, markerEnd))
                            runningCommand = null
                            pending.delete(0, markerEnd + 1)
                            if (before.isNotEmpty()) {
                                val crlf = before.replace("\r\n", "\n").replace("\n", "\r\n")
                                listener.onTerminalBytes(crlf, isSshStream = false)
                            }
                            listener.onLocalCommandFinished()
                            markerIdx = pending.indexOf(LOCAL_DONE_MARKER)
                        }
                        if (markerIdx >= 0) continue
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
                if (localProcess === proc) { // The user typed `exit`
                    runningCommand = null
                    listener.onLocalCommandFinished()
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
        runningCommand = TabNames.command(command)
        ioExecutor.execute {
            try {
                val out = localIn ?: return@execute
                // Send user command followed by a sentinel line so the UI knows exactly when it finishes
                val payload = "$command\nprintf '\\033]9;SEGORO_DONE;%s\\007' \"\$PWD\"\n"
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

    private val keepAliveMs: Int
        get() = if (inBackground) KEEPALIVE_BACKGROUND_MS else KEEPALIVE_INTERVAL_MS

    fun setInBackground(background: Boolean) {
        if (inBackground == background) return
        inBackground = background
        runCatching { sshJumpSession?.setServerAliveInterval(keepAliveMs) }
        runCatching { sshSession?.setServerAliveInterval(keepAliveMs) }
        if (!background) pingSsh() // Find out early if the connection died meanwhile
    }

    fun pingSsh() {
        val session = sshSession ?: return
        if (closed) return
        ioExecutor.execute { runCatching { session.sendKeepAliveMsg() } }
    }

    fun openSftpChannel(): ChannelSftp? {
        val sess = sshSession ?: return null
        if (!sess.isConnected) return null
        return runCatching {
            val ch = sess.openChannel("sftp") as ChannelSftp
            ch.connect(CONNECT_TIMEOUT_MS)
            ch
        }.getOrNull()
    }

    fun connectSsh(
        target: SshTarget,
        initialPassword: String? = null,
        privateKeyPem: String? = null,
        privateKeyBytes: ByteArray? = null,
        keyPassphrase: String? = null,
        jumpHop: JumpHopConfig? = null,
        localForwards: List<LocalForward> = emptyList()
    ) {
        if (connecting) {
            privateKeyBytes?.fill(0)
            jumpHop?.privateKeyBytes?.fill(0)
            listener.onTerminalBytes("\r\n[ssh] Connection already in progress.\r\n", isSshStream = false)
            return
        }
        disconnectSsh(silent = true)
        connecting = true
        listener.onTerminalBytes("\r\n[ssh] Connecting to ${target.display()}...\r\n", isSshStream = false)

        ioExecutor.execute {
            var jumpSession: Session? = null
            var session: Session? = null
            var channel: ChannelShell? = null
            var established = false
            var dropped = false
            var endReason = "Disconnected from ${target.display()}."
            val keyBytes = privateKeyBytes
                ?: privateKeyPem?.trim()?.takeIf { it.isNotEmpty() }?.toByteArray(StandardCharsets.UTF_8)
            val passBytes = keyPassphrase?.takeIf { it.isNotEmpty() }?.toByteArray(StandardCharsets.UTF_8)
            val initPwBytes = initialPassword?.takeIf { it.isNotEmpty() }?.toByteArray(StandardCharsets.UTF_8)

            try {
                ensureModernCryptoProvider()

                val knownHosts = File(appFilesDir, "known_hosts")
                if (!knownHosts.exists()) {
                    knownHosts.createNewFile()
                }

                var connectHost = target.host
                var connectPort = target.port
                var hostKeyAlias: String? = null

                if (jumpHop != null) {
                    listener.onTerminalBytes("[ssh] Opening jump host ${jumpHop.target.display()}...\r\n", isSshStream = false)
                    val jumpJsch = JSch()
                    jumpJsch.setKnownHosts(knownHosts.absolutePath)
                    if (jumpHop.privateKeyBytes != null) {
                        jumpJsch.addIdentity("segoro-jump-key", jumpHop.privateKeyBytes, null, null)
                    }
                    val js = jumpJsch.getSession(jumpHop.target.user, jumpHop.target.host, jumpHop.target.port)
                    jumpSession = js
                    js.setConfig("StrictHostKeyChecking", "ask")
                    js.setConfig("PreferredAuthentications", "publickey,keyboard-interactive,password")
                    js.setServerAliveInterval(keepAliveMs)
                    js.setServerAliveCountMax(KEEPALIVE_MAX_COUNT)
                    val jumpPwBytes = jumpHop.password?.takeIf { it.isNotEmpty() }?.toByteArray(StandardCharsets.UTF_8)
                    if (jumpPwBytes != null) {
                        js.setPassword(jumpPwBytes)
                        jumpPwBytes.fill(0)
                    }
                    js.userInfo = buildUserInfo(jumpHop.target, jumpHop.password, null)
                    js.connect(CONNECT_TIMEOUT_MS)
                    sshJumpSession = js

                    val ephemPort = js.setPortForwardingL("127.0.0.1", 0, target.host, target.port)
                    connectHost = "127.0.0.1"
                    connectPort = ephemPort
                    hostKeyAlias = "[${target.host}]:${target.port}"
                }

                val jsch = JSch()
                jsch.setKnownHosts(knownHosts.absolutePath)

                if (keyBytes != null) {
                    jsch.addIdentity("segoro-key", keyBytes, null, passBytes)
                }

                session = jsch.getSession(target.user, connectHost, connectPort)
                if (hostKeyAlias != null) {
                    session.setHostKeyAlias(hostKeyAlias)
                }
                session.setConfig("StrictHostKeyChecking", "ask")
                session.setConfig("PreferredAuthentications", "publickey,keyboard-interactive,password")
                session.setServerAliveInterval(keepAliveMs)
                session.setServerAliveCountMax(KEEPALIVE_MAX_COUNT)

                if (initPwBytes != null) {
                    session.setPassword(initPwBytes)
                }

                session.userInfo = buildUserInfo(target, initialPassword, keyPassphrase)
                session.connect(CONNECT_TIMEOUT_MS)

                for (fwd in localForwards) {
                    if (fwd.localPort in 1024..65535 && fwd.remotePort in 1..65535) {
                        runCatching {
                            session.setPortForwardingL("127.0.0.1", fwd.localPort, fwd.remoteHost, fwd.remotePort)
                            listener.onTerminalBytes(
                                "[ssh] Forwarding 127.0.0.1:${fwd.localPort} -> ${fwd.remoteHost}:${fwd.remotePort}\r\n",
                                isSshStream = false
                            )
                        }.onFailure { err ->
                            listener.onTerminalBytes(
                                "[ssh] Forward failed (${fwd.specString()}): ${err.message}\r\n",
                                isSshStream = false
                            )
                        }
                    }
                }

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
                wasDropped = false
                listener.onStatusChanged(sshLabel)

                val reader = InputStreamReader(input, StandardCharsets.UTF_8)
                val buf = CharArray(4096)
                while (true) {
                    val n = reader.read(buf)
                    if (n < 0 || sshSession !== session) break
                    if (n > 0) listener.onTerminalBytes(String(buf, 0, n), isSshStream = true)
                }
                dropped = brokeOff(session, channel)
                if (dropped) endReason = "Connection to ${target.display()} lost."
            } catch (e: Exception) {
                val msg = e.message ?: e.javaClass.simpleName
                if (established) {
                    dropped = true
                    endReason = "Connection to ${target.display()} lost: $msg"
                } else {
                    listener.onTerminalBytes("[ssh] Connection failed: $msg\r\n", isSshStream = false)
                }
            } finally {
                keyBytes?.fill(0)
                jumpHop?.privateKeyBytes?.fill(0)
                passBytes?.fill(0)
                initPwBytes?.fill(0)
                connecting = false
                runCatching { channel?.disconnect() }
                runCatching { session?.disconnect() }
                runCatching { jumpSession?.disconnect() }
                if (!established) {
                    sshChannel = null
                    sshSession = null
                    sshJumpSession = null
                    sshIn = null
                    listener.onLocalCommandFinished()
                } else if (sshSession === session) {
                    wasDropped = dropped
                    sshChannel = null
                    sshSession = null
                    sshJumpSession = null
                    sshIn = null
                    sshLabel = null
                    listener.onStatusChanged(null, "[ssh] $endReason")
                }
            }
        }
    }

    /** After the output ends: false if the remote shell exited, true if the connection died. */
    private fun brokeOff(session: Session, channel: ChannelShell): Boolean {
        repeat(10) {
            if (channel.exitStatus >= 0) return false
            if (!session.isConnected) return true
            Thread.sleep(50)
        }
        return false
    }

    fun forgetDrop() {
        wasDropped = false
    }

    private fun buildUserInfo(
        target: SshTarget,
        initialPassword: String?,
        keyPassphrase: String?
    ): UserInfo = object : UserInfo, UIKeyboardInteractive {
        private var passwordValue: String? = initialPassword

        override fun getPassword(): String? = passwordValue
        override fun getPassphrase(): String? = keyPassphrase

        override fun promptYesNo(message: String): Boolean {
            return listener.onConfirmHostKey(message)
        }

        override fun promptPassphrase(message: String): Boolean = !keyPassphrase.isNullOrEmpty()

        override fun promptPassword(message: String): Boolean {
            // JSch already tried the initial password, so being asked means it was refused.
            val entered = listener.onPromptPassword(target)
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
            if (prompt.size == 1 && (echo == null || !echo[0]) && !isOneTimePrompt(prompt[0]) && !passwordValue.isNullOrEmpty()) {
                val pw = passwordValue!!
                passwordValue = null
                return arrayOf(pw)
            }
            val responses = Array(prompt.size) { "" }
            for (idx in prompt.indices) {
                val label = prompt[idx].ifBlank { "Authentication" }
                val answer = if (isPasswordPrompt(label)) {
                    listener.onPromptPassword(target)
                } else {
                    listener.onPromptSecret(name?.ifBlank { "SSH Login" } ?: "SSH Login", label)
                } ?: return null
                responses[idx] = answer
            }
            return responses
        }
    }

    fun disconnectSsh(silent: Boolean = false) {
        if (!silent) wasDropped = false
        val label = sshLabel
        val ch = sshChannel
        val sess = sshSession
        val jumpSess = sshJumpSession
        sshChannel = null
        sshSession = null
        sshJumpSession = null
        sshIn = null
        sshLabel = null
        if (ch != null || sess != null || jumpSess != null) {
            Thread {
                runCatching { ch?.disconnect() }
                runCatching { sess?.disconnect() }
                runCatching { jumpSess?.disconnect() }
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
