#[cfg(target_os = "linux")]
use std::fs;
use std::process::Command;

/// Resolved proxy configuration for outbound `curl` commands.
#[allow(dead_code)]
#[derive(Debug, Clone, Default)]
pub struct ProxyConfig {
    pub http: Option<String>,
    pub https: Option<String>,
    pub all: Option<String>,
    pub no_proxy: Option<String>,
    /// Short human-readable summary for the Settings UI.
    pub summary: Option<String>,
}

impl ProxyConfig {
    pub fn apply_to(&self, cmd: &mut Command) {
        cmd.args(["--proxy-anyauth", "--globoff"]);
        if let Some(v) = &self.http {
            cmd.env("http_proxy", v).env("HTTP_PROXY", v);
        }
        if let Some(v) = &self.https {
            cmd.env("https_proxy", v).env("HTTPS_PROXY", v);
        }
        if let Some(v) = &self.all {
            cmd.env("all_proxy", v).env("ALL_PROXY", v);
        }
        if let Some(v) = &self.no_proxy {
            cmd.env("no_proxy", v).env("NO_PROXY", v);
        }
    }
}

/// Resolves proxy in priority order:
/// 1. User custom proxy from `config.toml`
/// 2. Inherited process environment (`https_proxy`, `http_proxy`, `all_proxy`)
/// 3. Linux desktop system proxy via `gsettings` (`org.gnome.system.proxy`, used by GNOME/MATE/Nde)
/// 4. KDE `kioslaverc`
/// 5. `/etc/environment`
pub fn resolve(custom: &str) -> ProxyConfig {
    let custom = custom.trim();
    if !custom.is_empty() {
        let normalized = normalize_proxy_url(custom, "http");
        return ProxyConfig {
            http: Some(normalized.clone()),
            https: Some(normalized.clone()),
            all: Some(normalized.clone()),
            no_proxy: Some("localhost,127.0.0.1,::1".to_string()),
            summary: Some(format!("自定义 · {normalized}")),
        };
    }

    if let Some(cfg) = from_env() {
        return cfg;
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(cfg) = from_gsettings() {
            return cfg;
        }
        if let Some(cfg) = from_kioslaverc() {
            return cfg;
        }
        if let Some(cfg) = from_etc_environment() {
            return cfg;
        }
    }

    ProxyConfig::default()
}

fn from_env() -> Option<ProxyConfig> {
    let get = |a: &str, b: &str| {
        std::env::var(a)
            .ok()
            .or_else(|| std::env::var(b).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let http = get("http_proxy", "HTTP_PROXY");
    let https = get("https_proxy", "HTTPS_PROXY");
    let all = get("all_proxy", "ALL_PROXY");
    let no_proxy = get("no_proxy", "NO_PROXY");

    let primary = https.as_ref().or(http.as_ref()).or(all.as_ref())?.clone();
    Some(ProxyConfig {
        http,
        https,
        all,
        no_proxy,
        summary: Some(format!("环境代理 · {primary}")),
    })
}

#[cfg(target_os = "linux")]
fn from_gsettings() -> Option<ProxyConfig> {
    let mode = gsettings_get("org.gnome.system.proxy", "mode")?;
    if mode != "manual" {
        return None;
    }

    let read_endpoint = |schema: &str, scheme: &str| -> Option<String> {
        let host = gsettings_get(schema, "host")?;
        if host.is_empty() {
            return None;
        }
        let port = gsettings_get(schema, "port")
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(0);
        if port == 0 {
            return None;
        }
        let clean_host = strip_scheme(&host);
        Some(format!("{scheme}://{clean_host}:{port}"))
    };

    let http = read_endpoint("org.gnome.system.proxy.http", "http");
    let https = read_endpoint("org.gnome.system.proxy.https", "http").or_else(|| http.clone());
    let socks = read_endpoint("org.gnome.system.proxy.socks", "socks5h");

    let primary = https.as_ref().or(http.as_ref()).or(socks.as_ref())?.clone();
    let ignore = gsettings_get("org.gnome.system.proxy", "ignore-hosts")
        .map(|raw| parse_gsettings_list(&raw))
        .filter(|s| !s.is_empty());

    Some(ProxyConfig {
        http,
        https,
        all: socks,
        no_proxy: ignore.or_else(|| Some("localhost,127.0.0.1,::1".to_string())),
        summary: Some(format!("系统代理 · {primary}")),
    })
}

#[cfg(target_os = "linux")]
fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Some(text.trim_matches('\'').trim_matches('"').to_string())
}

#[cfg(target_os = "linux")]
fn parse_gsettings_list(raw: &str) -> String {
    let inner = raw.trim().trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .map(|s| s.trim().trim_matches('\'').trim_matches('"'))
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(target_os = "linux")]
fn from_kioslaverc() -> Option<ProxyConfig> {
    let path = dirs::config_dir()?.join("kioslaverc");
    let content = fs::read_to_string(path).ok()?;
    let mut manual = false;
    let mut http = None;
    let mut https = None;
    let mut socks = None;

    for line in content.lines() {
        let line = line.trim();
        if line == "ProxyType=1" {
            manual = true;
        } else if let Some(v) = line.strip_prefix("httpProxy=") {
            http = parse_kde_proxy(v, "http");
        } else if let Some(v) = line.strip_prefix("httpsProxy=") {
            https = parse_kde_proxy(v, "http");
        } else if let Some(v) = line.strip_prefix("socksProxy=") {
            socks = parse_kde_proxy(v, "socks5h");
        }
    }

    if !manual {
        return None;
    }
    let https = https.or_else(|| http.clone());
    let primary = https.as_ref().or(http.as_ref()).or(socks.as_ref())?.clone();
    Some(ProxyConfig {
        http,
        https,
        all: socks,
        no_proxy: Some("localhost,127.0.0.1,::1".to_string()),
        summary: Some(format!("系统代理 · {primary}")),
    })
}

#[cfg(target_os = "linux")]
fn parse_kde_proxy(raw: &str, default_scheme: &str) -> Option<String> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    match parts.as_slice() {
        [host] if !host.is_empty() => Some(normalize_proxy_url(host, default_scheme)),
        [host, port] if !host.is_empty() && !port.is_empty() => {
            let clean = normalize_proxy_url(host, default_scheme);
            if clean
                .rsplit_once(':')
                .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
            {
                Some(clean)
            } else {
                Some(format!("{clean}:{port}"))
            }
        }
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn from_etc_environment() -> Option<ProxyConfig> {
    let content = fs::read_to_string("/etc/environment").ok()?;
    let mut http = None;
    let mut https = None;
    let mut all = None;
    let mut no_proxy = None;

    for line in content.lines() {
        let line = line.trim().trim_start_matches("export ").trim();
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        if val.is_empty() {
            continue;
        }
        match k.trim().to_ascii_lowercase().as_str() {
            "http_proxy" => http = Some(val),
            "https_proxy" => https = Some(val),
            "all_proxy" => all = Some(val),
            "no_proxy" => no_proxy = Some(val),
            _ => {}
        }
    }

    let primary = https.as_ref().or(http.as_ref()).or(all.as_ref())?.clone();
    Some(ProxyConfig {
        http,
        https,
        all,
        no_proxy,
        summary: Some(format!("系统代理 · {primary}")),
    })
}

fn normalize_proxy_url(raw: &str, default_scheme: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.contains("://") {
        trimmed.to_string()
    } else {
        format!("{default_scheme}://{trimmed}")
    }
}

#[cfg(target_os = "linux")]
fn strip_scheme(raw: &str) -> &str {
    raw.split_once("://")
        .map_or(raw, |(_, rest)| rest)
        .trim_end_matches('/')
}
