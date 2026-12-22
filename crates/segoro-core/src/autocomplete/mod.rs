mod catalog;
mod paths;
mod safety;
mod typo;

use std::collections::VecDeque;

use crate::ssh::{DiscoveredSshHost, SavedServer};

pub use safety::{check_safety_warning, SafetySeverity, SafetyWarning};

use catalog::{COMMAND_CATALOG, SUBCOMMAND_CATALOG};
use paths::{complete_filesystem_path, load_shell_history};
use typo::detect_command_typo;

pub(crate) const MAX_HISTORY_ENTRIES: usize = 500;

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

impl Default for AutocompleteEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AutocompleteEngine {
    pub fn new() -> Self {
        let mut history = VecDeque::with_capacity(MAX_HISTORY_ENTRIES);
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
        let mut pty_bytes =
            Vec::with_capacity(suggestion.erase_chars + suggestion.replacement.len() + 1);
        for _ in 0..suggestion.erase_chars {
            pty_bytes.push(0x7F);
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
            if matches!(first_cmd, "ssh" | "sftp" | "scp" | "rsync" | "ping")
                && !current_token.starts_with('-')
            {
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

            for &(parent, arg, desc, is_flag) in SUBCOMMAND_CATALOG {
                if parent == first_cmd {
                    let want_flag = current_token.starts_with('-');
                    if (want_flag && !is_flag)
                        || (!want_flag && is_flag && !current_token.is_empty())
                    {
                        continue;
                    }
                    if current_token.is_empty() || arg.starts_with(current_token) {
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

            if matches!(
                first_cmd,
                "cd" | "ls"
                    | "cat"
                    | "less"
                    | "head"
                    | "tail"
                    | "vim"
                    | "nano"
                    | "cp"
                    | "mv"
                    | "rm"
                    | "chmod"
                    | "tar"
                    | "scp"
                    | "open"
                    | "mkdir"
                    | "touch"
                    | "grep"
                    | "find"
                    | "python3"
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::RemoteProtocol;

    #[test]
    fn autocomplete_zero_mistake_typo_and_ssh_hosts() {
        let mut ac = AutocompleteEngine::new();
        let servers = vec![SavedServer {
            name: "Production".to_string(),
            protocol: RemoteProtocol::Ssh,
            host: "prod.example.com".to_string(),
            port: 2222,
            username: "deploy".to_string(),
            identity_file: String::new(),
        }];

        ac.push_str("shh", None, &servers, &[]);
        assert_eq!(
            ac.state.typo_detected,
            Some(("shh".to_string(), "ssh".to_string()))
        );
        assert_eq!(ac.state.suggestions[0].kind, SuggestionKind::TypoFix);

        let pty = ac.accept_suggestion(0, None, &servers, &[]).unwrap();
        assert_eq!(pty, b"\x7f\x7f\x7fssh ");

        assert!(ac.state.suggestions.iter().any(|s| {
            s.kind == SuggestionKind::SshHost && s.replacement.contains("deploy@prod.example.com")
        }));
    }

    #[test]
    fn safety_guard_catches_dangerous_commands() {
        let w = check_safety_warning("rm -rf /tmp/test && rm -rf /").unwrap();
        assert_eq!(w.severity, SafetySeverity::Danger);
        assert!(check_safety_warning("ls -la").is_none());
    }
}
