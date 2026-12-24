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

/// Local TCP port forward rule (`-L 127.0.0.1:local_port:remote_host:remote_port`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalForwardSpec {
    pub local_port: u16,
    pub remote_host: String,
    pub remote_port: u16,
}

/// Discovered host entry parsed from `~/.ssh/config` or `~/.ssh/known_hosts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredSshHost {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: u16,
    pub proxy_jump: Option<String>,
    pub local_forwards: Vec<LocalForwardSpec>,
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

/// Parse an OpenSSH `config` text safely (bounded, injection-proof, zero deps).
/// Supports `Host`, `HostName`, `User`, `Port`, `ProxyJump`, and `LocalForward`.
pub fn parse_ssh_config_text(text: &str) -> Vec<DiscoveredSshHost> {
    let bounded = if text.len() > MAX_CONFIG_FILE_BYTES {
        let mut end = MAX_CONFIG_FILE_BYTES;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        &text[..end]
    } else {
        text
    };

    let mut results = Vec::new();
    let mut seen = HashSet::new();
    let mut current: Option<DiscoveredSshHost> = None;

    for raw_line in bounded.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (key, val_rest) = if let Some((k, v)) = line.split_once('=') {
            let kt = k.trim();
            if !kt.contains(char::is_whitespace) {
                (kt, v.trim())
            } else {
                let mut parts = line.splitn(2, char::is_whitespace);
                (
                    parts.next().unwrap_or(""),
                    parts.next().unwrap_or("").trim(),
                )
            }
        } else {
            let mut parts = line.splitn(2, char::is_whitespace);
            (
                parts.next().unwrap_or(""),
                parts.next().unwrap_or("").trim(),
            )
        };
        if key.is_empty() || val_rest.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = val_rest.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }

        match key.to_ascii_lowercase().as_str() {
            "host" => {
                if let Some(entry) = current.take() {
                    if seen.insert(entry.alias.clone()) && results.len() < 200 {
                        results.push(entry);
                    }
                }
                let alias = tokens[0];
                if !alias.contains('*')
                    && !alias.contains('?')
                    && !alias.contains('!')
                    && validate_hostname(alias).is_ok()
                {
                    current = Some(DiscoveredSshHost {
                        alias: alias.to_string(),
                        hostname: None,
                        user: None,
                        port: 22,
                        proxy_jump: None,
                        local_forwards: Vec::new(),
                        source: "~/.ssh/config",
                    });
                }
            }
            "hostname" => {
                if let Some(ref mut entry) = current {
                    if let Ok(valid) = validate_hostname(tokens[0]) {
                        entry.hostname = Some(valid);
                    }
                }
            }
            "user" => {
                if let Some(ref mut entry) = current {
                    if let Ok(Some(valid)) = validate_optional_username(tokens[0]) {
                        entry.user = Some(valid);
                    }
                }
            }
            "port" => {
                if let Some(ref mut entry) = current {
                    if let Ok(p) = tokens[0].parse::<u16>() {
                        if p > 0 {
                            entry.port = p;
                        }
                    }
                }
            }
            "proxyjump" => {
                if let Some(ref mut entry) = current {
                    let jump = tokens[0].trim();
                    if !jump.eq_ignore_ascii_case("none")
                        && !jump.starts_with('-')
                        && jump.len() <= 128
                        && jump
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '-' | '_' | ':'))
                    {
                        entry.proxy_jump = Some(jump.to_string());
                    }
                }
            }
            "localforward" => {
                if let Some(ref mut entry) = current {
                    if tokens.len() >= 2 && entry.local_forwards.len() < 16 {
                        if let Some(spec) = parse_local_forward_tokens(tokens[0], tokens[1]) {
                            entry.local_forwards.push(spec);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(entry) = current {
        if seen.insert(entry.alias.clone()) && results.len() < 200 {
            results.push(entry);
        }
    }
    results
}

fn parse_local_forward_tokens(bind_spec: &str, dest_spec: &str) -> Option<LocalForwardSpec> {
    let local_port_str = bind_spec
        .rsplit_once(':')
        .map(|(_, p)| p)
        .unwrap_or(bind_spec);
    let local_port = local_port_str.parse::<u16>().ok()?;
    if local_port < 1024 {
        return None;
    }
    let (rhost, rport_str) = dest_spec.rsplit_once(':')?;
    let clean_host = rhost.trim_matches(|c| c == '[' || c == ']');
    let valid_host = validate_hostname(clean_host).ok()?;
    let remote_port = rport_str.parse::<u16>().ok()?;
    if remote_port == 0 {
        return None;
    }
    Some(LocalForwardSpec {
        local_port,
        remote_host: valid_host,
        remote_port,
    })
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
                for entry in parse_ssh_config_text(&text) {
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
                                proxy_jump: None,
                                local_forwards: Vec::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssh_config_with_jump_and_local_forward() {
        let cfg = r#"
Host *
    ServerAliveInterval 15

Host bastion
    HostName 203.0.113.10
    User ops
    Port 2222

Host app-prod
    HostName 10.0.1.50
    User deploy
    ProxyJump bastion
    LocalForward 127.0.0.1:8080 127.0.0.1:80
    LocalForward 5432 10.0.1.60:5432
"#;
        let hosts = parse_ssh_config_text(cfg);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].alias, "bastion");
        assert_eq!(hosts[0].hostname.as_deref(), Some("203.0.113.10"));
        assert_eq!(hosts[0].port, 2222);
        assert_eq!(hosts[1].alias, "app-prod");
        assert_eq!(hosts[1].proxy_jump.as_deref(), Some("bastion"));
        assert_eq!(hosts[1].local_forwards.len(), 2);
        assert_eq!(hosts[1].local_forwards[0].local_port, 8080);
        assert_eq!(hosts[1].local_forwards[0].remote_port, 80);
        assert_eq!(hosts[1].local_forwards[1].remote_host, "10.0.1.60");
    }
}
