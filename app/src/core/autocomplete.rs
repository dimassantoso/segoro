use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use crate::core::ssh::{DiscoveredSshHost, SavedServer};

const MAX_HISTORY_ENTRIES: usize = 500;
const MAX_FS_SUGGESTIONS: usize = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionKind {
    TypoFix,
    SshHost,
    History,
    Subcommand,
    Flag,
    Command,
    Path,
}

impl SuggestionKind {
    pub fn badge(self) -> &'static str {
        match self {
            SuggestionKind::TypoFix => "FIX",
            SuggestionKind::SshHost => "SSH",
            SuggestionKind::History => "HIST",
            SuggestionKind::Subcommand => "SUB",
            SuggestionKind::Flag => "FLAG",
            SuggestionKind::Command => "CMD",
            SuggestionKind::Path => "PATH",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Display text shown in chip / popup.
    pub label: String,
    /// Full replacement for the current token (or whole line if `replace_whole_line`).
    pub replacement: String,
    /// Plain-English explanation so users never make mistakes.
    pub description: String,
    pub kind: SuggestionKind,
    /// Number of characters at the end of current input to erase before inserting `replacement`.
    pub erase_chars: usize,
    pub score: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SafetyWarning {
    pub title: String,
    pub detail: String,
    pub severity: SafetySeverity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetySeverity {
    Caution,
    Danger,
}

#[derive(Debug, Clone, Default)]
pub struct AutocompleteState {
    pub current_line: String,
    pub suggestions: Vec<Suggestion>,
    pub selected_index: usize,
    pub typo_detected: Option<(String, String)>,
    pub safety_warning: Option<SafetyWarning>,
    pub ghost_suffix: String,
}

/// Zero-Mistake Autocomplete, Typo Guard & Destructive-Command Shield.
pub struct AutocompleteEngine {
    pub state: AutocompleteState,
    history: VecDeque<String>,
    history_cursor: Option<usize>,
}

impl AutocompleteEngine {
    pub fn new() -> Self {
        let mut history = VecDeque::with_capacity(MAX_HISTORY_ENTRIES);
        // Seed practical starter commands in history only if ~/.zsh_history isn't present.
        if !load_shell_history(&mut history) {
            for cmd in [
                "ls -la",
                "git status",
                "ssh -v ",
                "docker ps",
                "df -h",
                "top",
            ] {
                history.push_back(cmd.to_string());
            }
        }
        Self {
            state: AutocompleteState::default(),
            history,
            history_cursor: None,
        }
    }

    #[allow(dead_code)]
    pub fn history(&self) -> &VecDeque<String> {
        &self.history
    }

    #[allow(dead_code)]
    pub fn push_char(
        &mut self,
        ch: char,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) {
        self.history_cursor = None;
        self.state.current_line.push(ch);
        self.recompute(cwd, saved_servers, ssh_hosts);
    }

    pub fn push_str(
        &mut self,
        text: &str,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) {
        self.history_cursor = None;
        for ch in text.chars() {
            if !ch.is_control() {
                self.state.current_line.push(ch);
            }
        }
        self.recompute(cwd, saved_servers, ssh_hosts);
    }

    pub fn backspace(
        &mut self,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) {
        self.history_cursor = None;
        self.state.current_line.pop();
        self.recompute(cwd, saved_servers, ssh_hosts);
    }

    pub fn delete_word(
        &mut self,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) {
        let trimmed = self.state.current_line.trim_end();
        let cut = trimmed.rfind(' ').map(|i| i + 1).unwrap_or(0);
        self.state.current_line.truncate(cut);
        self.recompute(cwd, saved_servers, ssh_hosts);
    }

    pub fn clear_line(
        &mut self,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) {
        self.history_cursor = None;
        self.state.current_line.clear();
        self.recompute(cwd, saved_servers, ssh_hosts);
    }

    pub fn on_enter(
        &mut self,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) {
        let cmd = self.state.current_line.trim().to_string();
        if !cmd.is_empty() && self.history.front().map(|s| s != &cmd).unwrap_or(true) {
            if self.history.len() >= MAX_HISTORY_ENTRIES {
                self.history.pop_back();
            }
            self.history.push_front(cmd);
        }
        self.history_cursor = None;
        self.state.current_line.clear();
        self.recompute(cwd, saved_servers, ssh_hosts);
    }

    pub fn select_next(&mut self) {
        if !self.state.suggestions.is_empty() {
            self.state.selected_index =
                (self.state.selected_index + 1) % self.state.suggestions.len();
            self.update_ghost();
        }
    }

    #[allow(dead_code)]
    pub fn select_prev(&mut self) {
        if !self.state.suggestions.is_empty() {
            let len = self.state.suggestions.len();
            self.state.selected_index = (self.state.selected_index + len - 1) % len;
            self.update_ghost();
        }
    }

    /// Compute the exact PTY byte sequence to apply the chosen suggestion cleanly
    /// (sends backspaces for `erase_chars` then the replacement text) and updates local buffer.
    pub fn accept_suggestion(
        &mut self,
        index: usize,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) -> Option<Vec<u8>> {
        let suggestion = self.state.suggestions.get(index)?.clone();
        let mut pty_bytes = Vec::with_capacity(suggestion.erase_chars + suggestion.replacement.len() + 1);
        for _ in 0..suggestion.erase_chars {
            pty_bytes.push(0x7F); // DEL backspace to PTY
            self.state.current_line.pop();
        }

        let append_space = !matches!(suggestion.kind, SuggestionKind::Path)
            && !suggestion.replacement.ends_with('/')
            && !suggestion.replacement.ends_with(' ')
            && !suggestion.replacement.ends_with('=');

        pty_bytes.extend_from_slice(suggestion.replacement.as_bytes());
        self.state.current_line.push_str(&suggestion.replacement);
        if append_space {
            pty_bytes.push(b' ');
            self.state.current_line.push(' ');
        }

        self.recompute(cwd, saved_servers, ssh_hosts);
        Some(pty_bytes)
    }

    pub fn recompute(
        &mut self,
        cwd: Option<&str>,
        saved_servers: &[SavedServer],
        ssh_hosts: &[DiscoveredSshHost],
    ) {
        let line = self.state.current_line.clone();
        self.state.suggestions.clear();
        self.state.typo_detected = None;
        self.state.safety_warning = check_safety_warning(&line);
        self.state.selected_index = 0;

        let trimmed_start = line.trim_start();
        if trimmed_start.is_empty() {
            // Show helpful quick-start suggestions when prompt is empty.
            for (cmd, desc) in [
                ("ssh", "Connect securely to a remote server"),
                ("ls -la", "List all files with permissions"),
                ("git status", "Check repository changes"),
                ("docker ps", "List running containers"),
                ("cd", "Change working directory"),
            ] {
                self.state.suggestions.push(Suggestion {
                    label: cmd.to_string(),
                    replacement: cmd.to_string(),
                    description: desc.to_string(),
                    kind: SuggestionKind::Command,
                    erase_chars: 0,
                    score: 50,
                });
            }
            self.update_ghost();
            return;
        }

        let ends_with_space = line.ends_with(' ');
        let tokens: Vec<&str> = trimmed_start.split_whitespace().collect();
        let first_cmd = tokens.first().copied().unwrap_or("");
        let current_token = if ends_with_space {
            ""
        } else {
            tokens.last().copied().unwrap_or("")
        };
        let is_first_token = tokens.len() == 1 && !ends_with_space;

        // 1. Check command-level typo fix (zero-mistake core!)
        if is_first_token {
            if let Some((fixed, desc)) = detect_command_typo(first_cmd) {
                self.state.typo_detected = Some((first_cmd.to_string(), fixed.to_string()));
                self.state.suggestions.push(Suggestion {
                    label: format!("{} -> {}", first_cmd, fixed),
                    replacement: fixed.to_string(),
                    description: format!("Typo fix: {}", desc),
                    kind: SuggestionKind::TypoFix,
                    erase_chars: first_cmd.chars().count(),
                    score: 1000,
                });
            }
        } else if first_cmd == "cd.." {
            self.state.typo_detected = Some(("cd..".to_string(), "cd ..".to_string()));
            self.state.suggestions.push(Suggestion {
                label: "cd ..".to_string(),
                replacement: "cd ..".to_string(),
                description: "Typo fix: go up one directory".to_string(),
                kind: SuggestionKind::TypoFix,
                erase_chars: line.chars().count(),
                score: 1000,
            });
        }

        // 2. History prefix match
        let line_lower = trimmed_start.to_ascii_lowercase();
        for hist in &self.history {
            if hist.to_ascii_lowercase().starts_with(&line_lower) && hist != trimmed_start {
                self.state.suggestions.push(Suggestion {
                    label: hist.clone(),
                    replacement: hist.clone(),
                    description: "From recent command history".to_string(),
                    kind: SuggestionKind::History,
                    erase_chars: trimmed_start.chars().count(),
                    score: 650,
                });
                if self
                    .state
                    .suggestions
                    .iter()
                    .filter(|s| s.kind == SuggestionKind::History)
                    .count()
                    >= 2
                {
                    break;
                }
            }
        }

        // 3. First token: match known command catalog
        if is_first_token {
            let tok_lower = current_token.to_ascii_lowercase();
            for &(cmd, desc) in COMMAND_CATALOG {
                if cmd.starts_with(&tok_lower) && cmd != tok_lower {
                    self.state.suggestions.push(Suggestion {
                        label: cmd.to_string(),
                        replacement: cmd.to_string(),
                        description: desc.to_string(),
                        kind: SuggestionKind::Command,
                        erase_chars: current_token.chars().count(),
                        score: 500 - (cmd.len() as i32),
                    });
                }
            }
        } else {
            // 4. Context-aware SSH / SFTP / SCP host completion
            if matches!(first_cmd, "ssh" | "sftp" | "scp" | "rsync" | "ping") && !current_token.starts_with('-') {
                let tok_lower = current_token.to_ascii_lowercase();
                for srv in saved_servers {
                    let target = srv.display_target();
                    let matches_name = srv.name.to_ascii_lowercase().contains(&tok_lower)
                        || target.to_ascii_lowercase().contains(&tok_lower);
                    if tok_lower.is_empty() || matches_name {
                        let repl = if srv.port != 22 && first_cmd == "ssh" {
                            format!("-p {} {}", srv.port, target)
                        } else {
                            target.clone()
                        };
                        self.state.suggestions.push(Suggestion {
                            label: format!("{} ({})", srv.name, target),
                            replacement: repl,
                            description: format!("Saved {} server", srv.protocol.short_label()),
                            kind: SuggestionKind::SshHost,
                            erase_chars: current_token.chars().count(),
                            score: 800,
                        });
                    }
                }
                for host in ssh_hosts {
                    if tok_lower.is_empty()
                        || host.alias.to_ascii_lowercase().starts_with(&tok_lower)
                    {
                        let desc = match (&host.user, &host.hostname) {
                            (Some(u), Some(h)) => format!("{}@{} ({})", u, h, host.source),
                            (None, Some(h)) => format!("{} ({})", h, host.source),
                            _ => format!("SSH host from {}", host.source),
                        };
                        self.state.suggestions.push(Suggestion {
                            label: host.alias.clone(),
                            replacement: host.alias.clone(),
                            description: desc,
                            kind: SuggestionKind::SshHost,
                            erase_chars: current_token.chars().count(),
                            score: 760,
                        });
                    }
                }
            }

            // 5. Subcommands & flags for known commands
            for &(parent, arg, desc, is_flag) in SUBCOMMAND_CATALOG {
                if parent == first_cmd {
                    let want_flag = current_token.starts_with('-');
                    if (want_flag && !is_flag)
                        || (!want_flag && is_flag && !current_token.is_empty())
                    {
                        continue;
                    }
                    if current_token.is_empty() || arg.starts_with(current_token) {
                        // Don't re-suggest an already-completed subcommand
                        if !is_flag && tokens.len() > 2 {
                            continue;
                        }
                        self.state.suggestions.push(Suggestion {
                            label: arg.to_string(),
                            replacement: arg.to_string(),
                            description: desc.to_string(),
                            kind: if is_flag {
                                SuggestionKind::Flag
                            } else {
                                SuggestionKind::Subcommand
                            },
                            erase_chars: current_token.chars().count(),
                            score: if is_flag { 540 } else { 620 },
                        });
                    }
                }
            }

            // 6. Live local filesystem path completion
            if matches!(
                first_cmd,
                "cd" | "ls" | "cat" | "less" | "head" | "tail" | "vim" | "nano" | "cp" | "mv"
                    | "rm" | "chmod" | "tar" | "scp" | "open" | "mkdir" | "touch" | "grep"
                    | "find" | "python3"
            ) || current_token.starts_with("./")
                || current_token.starts_with('/')
                || current_token.starts_with("~/")
            {
                let dirs_only = first_cmd == "cd";
                for path_sug in complete_filesystem_path(current_token, cwd, dirs_only) {
                    self.state.suggestions.push(path_sug);
                }
            }
        }

        // Deduplicate & sort by score descending
        self.state.suggestions.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.label.len().cmp(&b.label.len()))
        });
        let mut deduped: Vec<Suggestion> = Vec::new();
        for s in self.state.suggestions.drain(..) {
            if !deduped.iter().any(|e| e.replacement == s.replacement) {
                deduped.push(s);
            }
            if deduped.len() >= 8 {
                break;
            }
        }
        self.state.suggestions = deduped;
        self.update_ghost();
    }

    fn update_ghost(&mut self) {
        self.state.ghost_suffix.clear();
        let Some(top) = self.state.suggestions.get(self.state.selected_index) else {
            return;
        };
        if top.kind == SuggestionKind::TypoFix {
            return;
        }
        let line = &self.state.current_line;
        if top.erase_chars == line.chars().count() {
            if let Some(rest) = top.replacement.strip_prefix(line.as_str()) {
                self.state.ghost_suffix = rest.to_string();
            }
        } else if top.erase_chars == 0 {
            self.state.ghost_suffix = top.replacement.clone();
        } else {
            let tail_start = line
                .char_indices()
                .rev()
                .nth(top.erase_chars.saturating_sub(1))
                .map(|(i, _)| i)
                .unwrap_or(0);
            let tail = &line[tail_start..];
            if let Some(rest) = top.replacement.strip_prefix(tail) {
                self.state.ghost_suffix = rest.to_string();
            }
        }
    }
}

/// Detect destructive or irreversible commands BEFORE the user hits Enter.
pub fn check_safety_warning(line: &str) -> Option<SafetyWarning> {
    let norm = line.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return None;
    }

    let dangerous_rules: &[(&str, &str, &str)] = &[
        (
            "rm -rf /",
            "Dangerous recursive delete on root",
            "This targets the root filesystem (/). Double-check the path before running.",
        ),
        (
            "rm -rf ~",
            "Dangerous recursive delete on home directory",
            "This will permanently erase everything in your home folder.",
        ),
        (
            "rm -rf *",
            "Wildcard recursive delete",
            "This deletes every file and subfolder in the current directory without undo.",
        ),
        (
            "chmod -r 777",
            "Overly permissive recursive chmod 777",
            "Making all files world-writable breaks SSH keys and system security.",
        ),
        (
            "dd if=",
            "Low-level disk write (dd)",
            "Verify of= target carefully — dd overwrites raw disks without confirmation.",
        ),
        (
            "mkfs",
            "Filesystem format command",
            "Formatting a partition permanently erases all stored data.",
        ),
        (
            ":(){:|:&};:",
            "Fork bomb detected",
            "This will freeze the machine by exhausting process limits.",
        ),
        (
            "git push --force",
            "Force push rewrites remote history",
            "Prefer `git push --force-with-lease` so you do not overwrite teammates' commits.",
        ),
        (
            "git push -f",
            "Force push rewrites remote history",
            "Prefer `git push --force-with-lease` to protect remote commits.",
        ),
        (
            "sudo shutdown",
            "System shutdown command",
            "If connected via SSH, this will power off the remote server immediately.",
        ),
        (
            "sudo reboot",
            "System reboot command",
            "This will disconnect active SSH sessions while the server restarts.",
        ),
    ];

    for &(needle, title, detail) in dangerous_rules {
        if norm.contains(needle) {
            let severity = if needle.starts_with("rm ")
                || needle.starts_with("dd ")
                || needle.starts_with("mkfs")
                || needle.starts_with(":(")
            {
                SafetySeverity::Danger
            } else {
                SafetySeverity::Caution
            };
            return Some(SafetyWarning {
                title: title.to_string(),
                detail: detail.to_string(),
                severity,
            });
        }
    }
    None
}

fn detect_command_typo(word: &str) -> Option<(&'static str, &'static str)> {
    let w = word.to_ascii_lowercase();
    if w.len() < 2 || w.starts_with('.') || w.starts_with('/') {
        return None;
    }
    // Exact match means no typo.
    if COMMAND_CATALOG.iter().any(|&(c, _)| c == w) {
        return None;
    }
    // Direct high-frequency typo map first.
    for &(typo, fix) in COMMON_TYPOS {
        if w == typo {
            let desc = COMMAND_CATALOG
                .iter()
                .find(|&&(c, _)| c == fix)
                .map(|&(_, d)| d)
                .unwrap_or("Known command");
            return Some((fix, desc));
        }
    }
    // Damerau-Levenshtein fuzzy match (distance 1 for short words, up to 2 for >=5 chars).
    let max_dist = if w.len() >= 5 { 2 } else { 1 };
    let mut best: Option<(&'static str, &'static str, usize)> = None;
    for &(cmd, desc) in COMMAND_CATALOG {
        // Skip if word is a valid prefix of a longer command (user is still typing!)
        if cmd.starts_with(&w) {
            return None;
        }
        let d = damerau_levenshtein(&w, cmd);
        if d <= max_dist {
            if best.map(|b| d < b.2).unwrap_or(true) {
                best = Some((cmd, desc, d));
            }
        }
    }
    best.map(|(c, d, _)| (c, d))
}

fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let m = a.len();
    let n = b.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for i in 0..=m {
        dp[i][0] = i;
    }
    for j in 0..=n {
        dp[0][j] = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                dp[i][j] = dp[i][j].min(dp[i - 2][j - 2] + 1);
            }
        }
    }
    dp[m][n]
}

fn complete_filesystem_path(token: &str, cwd: Option<&str>, dirs_only: bool) -> Vec<Suggestion> {
    let mut out = Vec::new();
    let base_dir = cwd
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| std::path::PathBuf::from("."));

    let (dir_prefix, file_prefix, search_dir) = if let Some(rest) = token.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
        match rest.rsplit_once('/') {
            Some((sub, fname)) => (
                format!("~/{}/", sub),
                fname.to_string(),
                Path::new(&home).join(sub),
            ),
            None => ("~/".to_string(), rest.to_string(), std::path::PathBuf::from(home)),
        }
    } else if let Some((sub, fname)) = token.rsplit_once('/') {
        let dir_part = if sub.is_empty() {
            "/".to_string()
        } else {
            format!("{}/", sub)
        };
        let target = if token.starts_with('/') {
            std::path::PathBuf::from(&dir_part)
        } else {
            base_dir.join(sub)
        };
        (dir_part, fname.to_string(), target)
    } else {
        (String::new(), token.to_string(), base_dir)
    };

    let Ok(entries) = fs::read_dir(&search_dir) else {
        return out;
    };

    for entry in entries.flatten().take(MAX_FS_SUGGESTIONS) {
        let Ok(name_os) = entry.file_name().into_string() else {
            continue;
        };
        if name_os.starts_with('.') && !file_prefix.starts_with('.') {
            continue;
        }
        if !name_os.starts_with(&file_prefix) {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if dirs_only && !is_dir {
            continue;
        }
        let suffix = if is_dir { "/" } else { "" };
        let repl = format!("{}{}{}", dir_prefix, name_os, suffix);
        out.push(Suggestion {
            label: format!("{}{}", name_os, suffix),
            replacement: repl,
            description: if is_dir {
                "Directory".to_string()
            } else {
                "File".to_string()
            },
            kind: SuggestionKind::Path,
            erase_chars: token.chars().count(),
            score: if is_dir { 520 } else { 490 },
        });
    }
    out
}

fn load_shell_history(history: &mut VecDeque<String>) -> bool {
    let Ok(home) = std::env::var("HOME") else {
        return false;
    };
    let candidates = [
        Path::new(&home).join(".zsh_history"),
        Path::new(&home).join(".bash_history"),
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            // Only parse tail (up to 64KB) so startup stays instantaneous
            let slice = if bytes.len() > 65536 {
                &bytes[bytes.len() - 65536..]
            } else {
                &bytes
            };
            let text = String::from_utf8_lossy(slice);
            for raw in text.lines().rev() {
                let cmd = if let Some((_, after)) = raw.split_once(';') {
                    if raw.starts_with(':') {
                        after.trim()
                    } else {
                        raw.trim()
                    }
                } else {
                    raw.trim()
                };
                if cmd.len() >= 2
                    && cmd.len() <= 200
                    && !cmd.contains('\0')
                    && !history.iter().any(|h| h == cmd)
                {
                    history.push_back(cmd.to_string());
                    if history.len() >= MAX_HISTORY_ENTRIES {
                        break;
                    }
                }
            }
            if !history.is_empty() {
                return true;
            }
        }
    }
    false
}

const COMMON_TYPOS: &[(&str, &str)] = &[
    ("gti", "git"),
    ("igt", "git"),
    ("sl", "ls"),
    ("ks", "ls"),
    ("shh", "ssh"),
    ("ssg", "ssh"),
    ("ssj", "ssh"),
    ("dcoker", "docker"),
    ("dokcer", "docker"),
    ("kubctl", "kubectl"),
    ("kubetcl", "kubectl"),
    ("pyhton", "python3"),
    ("pytohn", "python3"),
    ("crago", "cargo"),
    ("cagro", "cargo"),
    ("sduo", "sudo"),
    ("suod", "sudo"),
    ("mkdri", "mkdir"),
    ("claer", "clear"),
    ("celar", "clear"),
    ("exti", "exit"),
    ("eixt", "exit"),
    ("grpe", "grep"),
    ("gerp", "grep"),
    ("cta", "cat"),
    ("tial", "tail"),
    ("curl-", "curl"),
    ("tmxu", "tmux"),
    ("htpo", "htop"),
    ("pingg", "ping"),
    ("chmdo", "chmod"),
    ("chwon", "chown"),
    ("rsnyc", "rsync"),
    ("sytemctl", "systemctl"),
];

const COMMAND_CATALOG: &[(&str, &str)] = &[
    ("ssh", "Connect securely to a remote server"),
    ("scp", "Copy files securely over SSH"),
    ("sftp", "Interactive secure file transfer"),
    ("rsync", "Fast incremental file sync over SSH"),
    ("git", "Version control system"),
    ("docker", "Manage containers and images"),
    ("kubectl", "Control Kubernetes clusters"),
    ("systemctl", "Manage Linux systemd services"),
    ("journalctl", "Query systemd service logs"),
    ("tmux", "Terminal multiplexer (persistent sessions)"),
    ("ls", "List directory contents"),
    ("cd", "Change working directory"),
    ("pwd", "Print current working directory"),
    ("cat", "Display file contents"),
    ("less", "View file with scrolling"),
    ("head", "Show first lines of a file"),
    ("tail", "Show/follow last lines of a file"),
    ("grep", "Search text patterns in files"),
    ("find", "Search files and directories"),
    ("mkdir", "Create a new directory"),
    ("touch", "Create an empty file or update timestamp"),
    ("cp", "Copy files or directories"),
    ("mv", "Move or rename files"),
    ("rm", "Remove files or directories"),
    ("chmod", "Change file permissions"),
    ("chown", "Change file ownership"),
    ("curl", "Transfer data from or to a URL"),
    ("wget", "Download files from the web"),
    ("tar", "Create or extract archive files"),
    ("zip", "Compress files into a ZIP archive"),
    ("unzip", "Extract a ZIP archive"),
    ("ps", "List running processes"),
    ("top", "Live process & CPU monitor"),
    ("htop", "Interactive process viewer"),
    ("kill", "Send signal to terminate a process"),
    ("df", "Show disk space usage"),
    ("du", "Show directory disk usage"),
    ("free", "Display memory usage"),
    ("uname", "Print system kernel info"),
    ("whoami", "Show current logged-in user"),
    ("ping", "Test network reachability"),
    ("dig", "DNS lookup utility"),
    ("netstat", "Network connections and ports"),
    ("lsof", "List open files and listening ports"),
    ("ufw", "Manage firewall rules"),
    ("nginx", "Nginx web server control"),
    ("cargo", "Rust package manager & build tool"),
    ("rustc", "Rust compiler"),
    ("npm", "Node.js package manager"),
    ("node", "Run JavaScript with Node.js"),
    ("python3", "Run Python 3 interpreter"),
    ("pip3", "Python package installer"),
    ("brew", "macOS Homebrew package manager"),
    ("vim", "Modal terminal text editor"),
    ("nano", "Simple terminal text editor"),
    ("clear", "Clear terminal screen"),
    ("history", "Show command history"),
    ("export", "Set an environment variable"),
    ("env", "List environment variables"),
    ("man", "Open manual page for a command"),
    ("sudo", "Run command as administrator"),
    ("exit", "Close current shell session"),
    ("telnet", "Connect via Telnet protocol"),
    ("ftp", "Connect via FTP protocol"),
];

const SUBCOMMAND_CATALOG: &[(&str, &str, &str, bool)] = &[
    // SSH
    ("ssh", "-p", "Connect on a custom port (e.g. -p 2222)", true),
    ("ssh", "-i", "Specify private SSH identity key file", true),
    ("ssh", "-L", "Local port forwarding (local:host:remote)", true),
    ("ssh", "-D", "Dynamic SOCKS5 proxy tunnel", true),
    ("ssh", "-v", "Verbose debug output for connection issues", true),
    ("ssh", "-J", "Connect via jump / bastion host", true),
    ("ssh", "-A", "Forward SSH authentication agent", true),
    // Git
    ("git", "status", "Show working tree status", false),
    ("git", "pull", "Fetch and merge remote updates", false),
    ("git", "push", "Upload local commits to remote", false),
    ("git", "commit", "Record staged changes to repository", false),
    ("git", "checkout", "Switch branches or restore files", false),
    ("git", "switch", "Switch branches cleanly", false),
    ("git", "branch", "List, create, or delete branches", false),
    ("git", "diff", "Show line-by-line changes", false),
    ("git", "log", "Show commit history", false),
    ("git", "add", "Stage files for next commit", false),
    ("git", "stash", "Temporarily save uncommitted changes", false),
    ("git", "-m", "Commit message inline", true),
    ("git", "--oneline", "Compact one-line commit log", true),
    ("git", "--force-with-lease", "Safer force push", true),
    // Docker
    ("docker", "ps", "List running containers", false),
    ("docker", "images", "List local container images", false),
    ("docker", "logs", "Fetch container logs", false),
    ("docker", "exec", "Run a command inside a container", false),
    ("docker", "compose", "Manage multi-container apps", false),
    ("docker", "build", "Build image from Dockerfile", false),
    ("docker", "restart", "Restart a container", false),
    ("docker", "-it", "Interactive TTY session", true),
    ("docker", "-f", "Follow live output", true),
    // Kubectl
    ("kubectl", "get", "List Kubernetes resources (pods, svc, nodes)", false),
    ("kubectl", "logs", "Print logs for a pod container", false),
    ("kubectl", "describe", "Show detailed state of a resource", false),
    ("kubectl", "apply", "Apply configuration manifest", false),
    ("kubectl", "exec", "Execute command in a container", false),
    ("kubectl", "-n", "Target Kubernetes namespace", true),
    ("kubectl", "-A", "Across all namespaces", true),
    // Systemctl
    ("systemctl", "status", "Check service status & recent logs", false),
    ("systemctl", "restart", "Restart a system service", false),
    ("systemctl", "start", "Start a stopped service", false),
    ("systemctl", "stop", "Stop a running service", false),
    ("systemctl", "reload", "Reload service config without downtime", false),
    ("systemctl", "enable", "Enable service on boot", false),
    // Tmux
    ("tmux", "new", "Create a new persistent tmux session", false),
    ("tmux", "attach", "Reattach to an existing session", false),
    ("tmux", "ls", "List active tmux sessions", false),
    ("tmux", "-s", "Name the new session", true),
    ("tmux", "-t", "Target session name", true),
    // Cargo
    ("cargo", "build", "Compile the Rust project", false),
    ("cargo", "run", "Build and run binary", false),
    ("cargo", "test", "Execute unit & integration tests", false),
    ("cargo", "check", "Fast compile check without codegen", false),
    ("cargo", "clippy", "Run Rust lint checks", false),
    ("cargo", "--release", "Optimized release build", true),
    // Common Unix flags
    ("ls", "-la", "Long format including hidden dotfiles", true),
    ("ls", "-lh", "Long format with human-readable sizes", true),
    ("tail", "-f", "Follow file output live as it grows", true),
    ("tail", "-n", "Number of trailing lines to show", true),
    ("grep", "-rn", "Recursive search with line numbers", true),
    ("grep", "-i", "Case-insensitive search", true),
    ("curl", "-I", "Fetch HTTP response headers only", true),
    ("curl", "-sS", "Silent mode but show errors", true),
    ("curl", "-X", "Specify HTTP request method", true),
    ("tar", "-xzvf", "Extract gzipped .tar.gz archive", true),
    ("tar", "-czvf", "Create gzipped .tar.gz archive", true),
    ("df", "-h", "Human-readable disk sizes (GB/MB)", true),
    ("du", "-sh", "Summary size of current folder", true),
    ("rsync", "-avz", "Archive, verbose, compressed sync", true),
    ("rsync", "--progress", "Show per-file transfer progress", true),
];
