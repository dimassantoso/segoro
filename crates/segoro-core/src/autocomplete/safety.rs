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
            "Verify of= target carefully: dd overwrites raw disks without confirmation.",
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
