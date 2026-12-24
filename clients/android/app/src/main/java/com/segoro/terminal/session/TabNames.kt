package com.segoro.terminal.session

/** Works out what a tab is called when the user has not named it. */
object TabNames {
    private const val MAX_CUSTOM_LEN = 40
    private const val MAX_CHIP_LEN = 20

    /** Title the emulator starts with, before any program has set one. */
    private const val UNSET_TITLE = "zsh"

    /** The `user@host: dir` title most Linux shells set. */
    private val PROMPT_TITLE = Regex("""^[^\s@:]+@[^\s:]+:\s*(\S.*)$""")
    private val ASSIGNMENT = Regex("""^[A-Za-z_][A-Za-z0-9_]*=.*""")
    private val PREFIX_COMMANDS = setOf("sudo", "nohup", "exec", "time")

    /** Cleans a name the user typed. Null means "go back to the automatic name". */
    fun custom(raw: String): String? = clean(raw).take(MAX_CUSTOM_LEN).trim().ifEmpty { null }

    fun ssh(savedLabel: String?, target: SshTarget, title: String?): String {
        val saved = savedLabel?.takeIf { it.isNotBlank() && it != target.display() }
        val cleaned = clean(title.orEmpty())
        if (cleaned.isEmpty() || cleaned == UNSET_TITLE) return saved ?: target.display()
        val dir = PROMPT_TITLE.find(cleaned)?.groupValues?.get(1) ?: return cleaned
        return "${saved ?: target.host}:${lastPart(dir)}"
    }

    fun directory(path: String, home: String): String =
        if (path.trimEnd('/') == home.trimEnd('/')) "~" else lastPart(path)

    /** Program name of a command line, such as `ping` for `sudo /bin/ping -c 3 host`. */
    fun command(line: String): String? =
        line.trim().split(Regex("""\s+"""))
            .map { it.trim('(', ')', '{', '}', ';', '&', '|') }
            .firstOrNull { it.isNotEmpty() && it !in PREFIX_COMMANDS && !ASSIGNMENT.matches(it) }
            ?.let { lastPart(it) }

    fun chip(name: String): String =
        if (name.length <= MAX_CHIP_LEN) name else name.take(MAX_CHIP_LEN - 1).trimEnd() + "…"

    private fun lastPart(path: String): String =
        path.trimEnd('/').substringAfterLast('/').ifEmpty { "/" }

    private fun clean(raw: String): String = raw.filterNot { it.isISOControl() }.trim()
}
