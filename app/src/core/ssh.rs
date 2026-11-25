use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;

const MAX_CONFIG_FILE_BYTES: usize = 256 * 1024;
const MAX_SAVED_SERVERS: usize = 128;

/// Remote connection protocols matching macOS Terminal's [ServiceBrowser reloadServices] (0x10003d746).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteProtocol {
    Ssh,
    SshV2,
    Sftp,
    Ftp,
    Telnet,
}

impl RemoteProtocol {
    pub fn label(self) -> &'static str {
        match self {
            RemoteProtocol::Ssh => "Secure Shell (ssh)",
            RemoteProtocol::SshV2 => "SSH Protocol 2 (ssh -2)",
            RemoteProtocol::Sftp => "Secure File Transfer (sftp)",
            RemoteProtocol::Ftp => "File Transfer (ftp)",
            RemoteProtocol::Telnet => "Remote Login (telnet)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            RemoteProtocol::Ssh => "SSH",
            RemoteProtocol::SshV2 => "SSHv2",
            RemoteProtocol::Sftp => "SFTP",
            RemoteProtocol::Ftp => "FTP",
            RemoteProtocol::Telnet => "Telnet",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            RemoteProtocol::Ssh => "ssh",
            RemoteProtocol::SshV2 => "ssh2",
            RemoteProtocol::Sftp => "sftp",
            RemoteProtocol::Ftp => "ftp",
            RemoteProtocol::Telnet => "telnet",
        }
    }

    pub fn from_code(code: &str) -> Self {
        match code.trim() {
            "ssh2" => RemoteProtocol::SshV2,
            "sftp" => RemoteProtocol::Sftp,
            "ftp" => RemoteProtocol::Ftp,
            "telnet" => RemoteProtocol::Telnet,
            _ => RemoteProtocol::Ssh,
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            RemoteProtocol::Ssh | RemoteProtocol::SshV2 | RemoteProtocol::Sftp => 22,
            RemoteProtocol::Ftp => 21,
            RemoteProtocol::Telnet => 23,
        }
    }
}

/// Saved remote server profile. Never stores plaintext passwords.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedServer {
    pub name: String,
    pub protocol: RemoteProtocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub identity_file: String,
}

impl SavedServer {
    pub fn display_target(&self) -> String {
        let user_prefix = if self.username.trim().is_empty() {
            String::new()
        } else {
            format!("{}@", self.username.trim())
        };
        if self.port != self.protocol.default_port() {
            format!("{}{}:{}", user_prefix, self.host.trim(), self.port)
        } else {
            format!("{}{}", user_prefix, self.host.trim())
        }
    }

    /// Build a safe, injection-proof (program, argv) pair matching macOS Terminal's
    /// port-flag conventions (`dashport` for ssh, `oport` for sftp, `appendport` for ftp/telnet).
    pub fn build_command(&self) -> Result<(String, Vec<String>), String> {
        let host = validate_hostname(&self.host)?;
        let user = validate_optional_username(&self.username)?;
        let port = validate_port(self.port)?;
        let identity = validate_optional_path(&self.identity_file)?;

        let destination = match user {
            Some(u) => format!("{}@{}", u, host),
            None => host.clone(),
        };

        let (prog, mut argv) = match self.protocol {
            RemoteProtocol::Ssh | RemoteProtocol::SshV2 => {
                let mut args = vec!["ssh".to_string()];
                if self.protocol == RemoteProtocol::SshV2 {
                    args.push("-2".to_string());
                }
                if port != 22 {
                    args.push("-p".to_string());
                    args.push(port.to_string());
                }
                if let Some(id) = identity {
                    args.push("-i".to_string());
                    args.push(id);
                }
                args.push("--".to_string());
                args.push(destination);
                ("ssh".to_string(), args)
            }
            RemoteProtocol::Sftp => {
                let mut args = vec!["sftp".to_string()];
                if port != 22 {
                    args.push(format!("-oPort={}", port));
                }
                if let Some(id) = identity {
                    args.push("-i".to_string());
                    args.push(id);
                }
                args.push("--".to_string());
                args.push(destination);
                ("sftp".to_string(), args)
            }
            RemoteProtocol::Ftp => {
                let mut args = vec!["ftp".to_string(), host];
                if port != 21 {
                    args.push(port.to_string());
                }
                ("ftp".to_string(), args)
            }
            RemoteProtocol::Telnet => {
                let mut args = vec!["telnet".to_string(), host];
                if port != 23 {
                    args.push(port.to_string());
                }
                ("telnet".to_string(), args)
            }
        };

        if argv.is_empty() {
            argv.push(prog.clone());
        }
        Ok((prog, argv))
    }

    pub fn preview_command_line(&self) -> String {
        match self.build_command() {
            Ok((_, argv)) => argv.join(" "),
            Err(e) => format!("(invalid: {})", e),
        }
    }
}

/// Discovered host entry parsed from `~/.ssh/config` or `~/.ssh/known_hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSshHost {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: u16,
    pub source: &'static str,
}

impl DiscoveredSshHost {
    pub fn to_saved_server(&self) -> SavedServer {
        SavedServer {
            name: self.alias.clone(),
            protocol: RemoteProtocol::Ssh,
            host: self.alias.clone(),
            port: self.port,
            username: self.user.clone().unwrap_or_default(),
            identity_file: String::new(),
        }
    }
}

/// Strict validation against OpenSSH option injection (no leading `-`, no whitespace/control chars).
pub fn validate_hostname(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Host cannot be empty".to_string());
    }
    if trimmed.len() > 253 {
        return Err("Host name is too long".to_string());
    }
    if trimmed.starts_with('-') {
        return Err("Host cannot start with '-'".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
    {
        return Err("Host contains invalid characters".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn validate_optional_username(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 64 {
        return Err("Username is too long".to_string());
    }
    if trimmed.starts_with('-') {
        return Err("Username cannot start with '-'".to_string());
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err("Username contains invalid characters".to_string());
    }
    Ok(Some(trimmed.to_string()))
}

pub fn validate_port(port: u16) -> Result<u16, String> {
    if port == 0 {
        return Err("Port must be between 1 and 65535".to_string());
    }
    Ok(port)
}

pub fn validate_optional_path(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.starts_with('-') || trimmed.contains('\0') || trimmed.contains('\n') {
        return Err("Invalid identity file path".to_string());
    }
    let expanded = if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            format!("{}/{}", home, rest)
        } else {
            trimmed.to_string()
        }
    } else {
        trimmed.to_string()
    };
    Ok(Some(expanded))
}

/// Parse `ssh://user@host:port` or `telnet://host:port` URLs (matching macOS Terminal Info.plist).
pub fn parse_remote_url(url: &str) -> Option<SavedServer> {
    let trimmed = url.trim();
    let (protocol, rest) = if let Some(r) = trimmed.strip_prefix("ssh://") {
        (RemoteProtocol::Ssh, r)
    } else if let Some(r) = trimmed.strip_prefix("sftp://") {
        (RemoteProtocol::Sftp, r)
    } else if let Some(r) = trimmed.strip_prefix("telnet://") {
        (RemoteProtocol::Telnet, r)
    } else {
        return None;
    };
    let authority = rest.split('/').next()?;
    let (username, host_port) = match authority.split_once('@') {
        Some((u, hp)) => (u.to_string(), hp),
        None => (String::new(), authority),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) => (
            h.to_string(),
            p.parse::<u16>().unwrap_or_else(|_| protocol.default_port()),
        ),
        None => (host_port.to_string(), protocol.default_port()),
    };
    validate_hostname(&host).ok()?;
    Some(SavedServer {
        name: host.clone(),
        protocol,
        host,
        port,
        username,
        identity_file: String::new(),
    })
}

fn config_store_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    Some(PathBuf::from(home).join(".config").join("segoro").join("connections.tsv"))
}

fn escape_field(s: &str) -> String {
    s.replace('\t', " ").replace('\n', " ").replace('\r', " ")
}

/// Zero-dependency TSV store for saved server bookmarks (never stores passwords).
pub fn load_saved_servers() -> Vec<SavedServer> {
    let Some(path) = config_store_path() else {
        return Vec::new();
    };
    let Ok(meta) = fs::metadata(&path) else {
        return Vec::new();
    };
    if meta.len() as usize > MAX_CONFIG_FILE_BYTES {
        return Vec::new();
    }
    let Ok(content) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for line in content.lines().take(MAX_SAVED_SERVERS) {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.len() < 5 {
            continue;
        }
        let protocol = RemoteProtocol::from_code(cols[1]);
        let port = cols[3]
            .parse::<u16>()
            .ok()
            .filter(|&p| p > 0)
            .unwrap_or_else(|| protocol.default_port());
        let host = cols[2].to_string();
        if validate_hostname(&host).is_err() {
            continue;
        }
        out.push(SavedServer {
            name: cols[0].to_string(),
            protocol,
            host,
            port,
            username: cols[4].to_string(),
            identity_file: cols.get(5).copied().unwrap_or("").to_string(),
        });
    }
    out
}

pub fn save_servers(servers: &[SavedServer]) -> Result<(), String> {
    let Some(path) = config_store_path() else {
        return Err("HOME directory is not set".to_string());
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out = String::from("# name\tprotocol\thost\tport\tusername\tidentity_file\n");
    for s in servers.iter().take(MAX_SAVED_SERVERS) {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\n",
            escape_field(&s.name),
            s.protocol.code(),
            escape_field(&s.host),
            s.port,
            escape_field(&s.username),
            escape_field(&s.identity_file)
        ));
    }
    fs::write(&path, out).map_err(|e| e.to_string())
}

/// Discover SSH hosts safely from `~/.ssh/config` and `~/.ssh/known_hosts` (read-only, bounded).
pub fn discover_ssh_hosts() -> Vec<DiscoveredSshHost> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();

    let Ok(home) = std::env::var("HOME") else {
        return results;
    };
    let ssh_dir = PathBuf::from(home).join(".ssh");

    // 1. Parse ~/.ssh/config
    let cfg_path = ssh_dir.join("config");
    if let Ok(meta) = fs::metadata(&cfg_path) {
        if (meta.len() as usize) <= MAX_CONFIG_FILE_BYTES {
            if let Ok(text) = fs::read_to_string(&cfg_path) {
                let mut current: Option<DiscoveredSshHost> = None;
                for raw_line in text.lines() {
                    let line = raw_line.split('#').next().unwrap_or("").trim();
                    if line.is_empty() {
                        continue;
                    }
                    let mut parts = line.split_whitespace();
                    let Some(key) = parts.next() else { continue };
                    let rest: Vec<&str> = parts.collect();
                    if rest.is_empty() {
                        continue;
                    }
                    match key.to_ascii_lowercase().as_str() {
                        "host" => {
                            if let Some(entry) = current.take() {
                                if seen.insert(entry.alias.clone()) {
                                    results.push(entry);
                                }
                            }
                            let alias = rest[0];
                            if !alias.contains('*')
                                && !alias.contains('?')
                                && validate_hostname(alias).is_ok()
                            {
                                current = Some(DiscoveredSshHost {
                                    alias: alias.to_string(),
                                    hostname: None,
                                    user: None,
                                    port: 22,
                                    source: "~/.ssh/config",
                                });
                            }
                        }
                        "hostname" => {
                            if let Some(ref mut entry) = current {
                                entry.hostname = Some(rest[0].to_string());
                            }
                        }
                        "user" => {
                            if let Some(ref mut entry) = current {
                                entry.user = Some(rest[0].to_string());
                            }
                        }
                        "port" => {
                            if let Some(ref mut entry) = current {
                                if let Ok(p) = rest[0].parse::<u16>() {
                                    if p > 0 {
                                        entry.port = p;
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(entry) = current {
                    if seen.insert(entry.alias.clone()) {
                        results.push(entry);
                    }
                }
            }
        }
    }

    // 2. Parse unhashed hostnames from ~/.ssh/known_hosts
    let kh_path = ssh_dir.join("known_hosts");
    if let Ok(meta) = fs::metadata(&kh_path) {
        if (meta.len() as usize) <= MAX_CONFIG_FILE_BYTES {
            if let Ok(text) = fs::read_to_string(&kh_path) {
                for raw_line in text.lines().take(500) {
                    let line = raw_line.trim();
                    if line.is_empty() || line.starts_with('#') || line.starts_with('|') {
                        continue;
                    }
                    let Some(first_field) = line.split_whitespace().next() else {
                        continue;
                    };
                    for candidate in first_field.split(',') {
                        let (host, port) = if let Some(inner) = candidate.strip_prefix('[') {
                            match inner.split_once("]:") {
                                Some((h, p)) => (h, p.parse::<u16>().unwrap_or(22)),
                                None => continue,
                            }
                        } else {
                            (candidate, 22)
                        };
                        if validate_hostname(host).is_ok() && seen.insert(host.to_string()) {
                            results.push(DiscoveredSshHost {
                                alias: host.to_string(),
                                hostname: Some(host.to_string()),
                                user: None,
                                port,
                                source: "known_hosts",
                            });
                        }
                    }
                }
            }
        }
    }

    results
}
