use std::collections::VecDeque;
use std::fs;
use std::path::Path;

use super::{Suggestion, SuggestionKind, MAX_HISTORY_ENTRIES};

const MAX_FS_SUGGESTIONS: usize = 120;

pub(crate) fn complete_filesystem_path(
    token: &str,
    cwd: Option<&str>,
    dirs_only: bool,
) -> Vec<Suggestion> {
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
            None => (
                "~/".to_string(),
                rest.to_string(),
                std::path::PathBuf::from(home),
            ),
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

pub(crate) fn load_shell_history(history: &mut VecDeque<String>) -> bool {
    let Ok(home) = std::env::var("HOME") else {
        return false;
    };
    let candidates = [
        Path::new(&home).join(".zsh_history"),
        Path::new(&home).join(".bash_history"),
    ];
    for path in candidates {
        if let Ok(bytes) = fs::read(&path) {
            // Only parse tail (up to 64KB) so startup stays instantaneous.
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
