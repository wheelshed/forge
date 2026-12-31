//! Built-in GitHub self-updater adapted from Winc & Flint (`wheelshed/flint`).
//!
//! - Uses `releases/latest` redirect (zero GitHub API rate limit).
//! - Auto-detects corporate system proxy (`gsettings` / env / config override).
//! - Verifies SHA-256 checksum before atomically replacing the binary or installing RPM.
//! - Relaunches via a detached `process_group(0)` waiter after the window loop exits cleanly.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, SystemTime};

use crate::install::InstallKind;
use crate::proxy::{self, ProxyConfig};

const AUTO_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 3600);
static RELAUNCH_PENDING: AtomicBool = AtomicBool::new(false);

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST_RELEASE_URL: &str = "https://github.com/wheelshed/forge/releases/latest";
const RELEASE_DOWNLOAD_BASE: &str = "https://github.com/wheelshed/forge/releases/download";
const ASSET_TARBALL: &str = "forge-linux-x86_64.tar.gz";
const ASSET_SHA256: &str = "forge-linux-x86_64.tar.gz.sha256";
const ASSET_RPM: &str = "forge-linux-x86_64.rpm";
const ASSET_RPM_SHA256: &str = "forge-linux-x86_64.rpm.sha256";

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub version: String,
    pub tarball_url: Option<String>,
    pub sha256_url: Option<String>,
    pub rpm_url: Option<String>,
    pub rpm_sha256_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadStage {
    Downloading,
    Verifying,
    Installing,
}

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        #[allow(dead_code)]
        version: String,
        progress: Option<u8>,
        stage: DownloadStage,
    },
    ReadyToRestart(#[allow(dead_code)] String),
    Error(String),
}

pub enum UpdateMsg {
    Checked(Result<Option<ReleaseInfo>, String>),
    Progress {
        progress: Option<u8>,
        stage: DownloadStage,
    },
    Installed(Result<String, String>),
}

pub struct Updater {
    tx: Sender<UpdateMsg>,
    rx: Receiver<UpdateMsg>,
    pub kind: InstallKind,
    pub state: UpdateState,
    last_checked: Option<SystemTime>,
    last_available: Option<ReleaseInfo>,
}

impl Updater {
    pub fn new(kind: InstallKind) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            tx,
            rx,
            kind,
            state: UpdateState::Idle,
            last_checked: None,
            last_available: None,
        }
    }

    pub fn retry_available(&self) -> Option<ReleaseInfo> {
        self.last_available.clone()
    }

    pub fn supports_silent_auto(&self) -> bool {
        self.kind == InstallKind::UserWritable
    }

    pub fn maybe_auto_check(&mut self, custom_proxy: String, wake: impl Fn() + Send + 'static) {
        if matches!(
            self.state,
            UpdateState::Checking
                | UpdateState::Available(_)
                | UpdateState::Downloading { .. }
                | UpdateState::ReadyToRestart(_)
        ) {
            return;
        }
        let due = self.last_checked.is_none_or(|t| {
            SystemTime::now()
                .duration_since(t)
                .unwrap_or(AUTO_CHECK_INTERVAL)
                >= AUTO_CHECK_INTERVAL
        });
        if due {
            self.start_check(custom_proxy, wake);
        }
    }

    pub fn start_check(&mut self, custom_proxy: String, wake: impl Fn() + Send + 'static) {
        if matches!(
            self.state,
            UpdateState::Checking
                | UpdateState::Downloading { .. }
                | UpdateState::ReadyToRestart(_)
        ) {
            return;
        }
        self.last_checked = Some(SystemTime::now());
        self.state = UpdateState::Checking;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let proxy_cfg = proxy::resolve(&custom_proxy);
            let res = fetch_latest_release(&proxy_cfg);
            let _ = tx.send(UpdateMsg::Checked(res));
            wake();
        });
    }

    pub fn start_download(
        &mut self,
        info: ReleaseInfo,
        custom_proxy: String,
        wake: impl Fn() + Send + 'static,
    ) {
        if matches!(
            self.state,
            UpdateState::Downloading { .. } | UpdateState::ReadyToRestart(_)
        ) {
            return;
        }
        self.last_available = Some(info.clone());
        let version = info.version.clone();
        let kind = self.kind;
        self.state = UpdateState::Downloading {
            version,
            progress: Some(0),
            stage: DownloadStage::Downloading,
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let proxy_cfg = proxy::resolve(&custom_proxy);
            let report = |progress: Option<u8>, stage: DownloadStage| {
                let _ = tx.send(UpdateMsg::Progress { progress, stage });
                wake();
            };
            let res = match kind {
                InstallKind::UserWritable => {
                    download_and_replace_tarball(&info, &proxy_cfg, &report)
                }
                InstallKind::SystemPackage => download_and_install_rpm(&info, &proxy_cfg, &report),
            };
            let _ = tx.send(UpdateMsg::Installed(res));
            wake();
        });
    }

    pub fn poll(
        &mut self,
        auto_download: bool,
        custom_proxy: &str,
        make_wake: impl Fn() -> Box<dyn Fn() + Send>,
    ) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                UpdateMsg::Checked(Ok(Some(info))) => {
                    self.last_available = Some(info.clone());
                    if auto_download && self.supports_silent_auto() {
                        let wake = make_wake();
                        self.start_download(info, custom_proxy.to_string(), wake);
                    } else {
                        self.state = UpdateState::Available(info);
                    }
                }
                UpdateMsg::Checked(Ok(None)) => {
                    self.last_available = None;
                    self.state = UpdateState::UpToDate;
                }
                UpdateMsg::Checked(Err(err)) => {
                    self.state = UpdateState::Error(err);
                }
                UpdateMsg::Progress { progress, stage } => {
                    if let UpdateState::Downloading {
                        progress: cur_pct,
                        stage: cur_stage,
                        ..
                    } = &mut self.state
                    {
                        *cur_pct = progress;
                        *cur_stage = stage;
                    }
                }
                UpdateMsg::Installed(Ok(ver)) => {
                    self.state = UpdateState::ReadyToRestart(ver);
                }
                UpdateMsg::Installed(Err(err)) => {
                    self.state = UpdateState::Error(err);
                }
            }
        }
        changed
    }
}

fn curl_cmd(proxy_cfg: &ProxyConfig) -> Command {
    let mut cmd = Command::new("curl");
    proxy_cfg.apply_to(&mut cmd);
    cmd
}

fn fetch_latest_release(proxy_cfg: &ProxyConfig) -> Result<Option<ReleaseInfo>, String> {
    let output = curl_cmd(proxy_cfg)
        .args([
            "-fsSL",
            "--connect-timeout",
            "8",
            "--max-time",
            "15",
            "-o",
            "/dev/null",
            "-w",
            "%{url_effective}",
            "-H",
            "User-Agent: forge-updater",
            LATEST_RELEASE_URL,
        ])
        .output()
        .map_err(|_| "缺少 curl".to_string())?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("404") {
            return Ok(None);
        }
        return Err("无法连接 GitHub".to_string());
    }

    let final_url = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let Some((_, tag)) = final_url.rsplit_once("/releases/tag/") else {
        return Ok(None);
    };
    let tag = tag.split(['?', '#']).next().unwrap_or(tag).trim();
    if tag.is_empty() {
        return Ok(None);
    }

    let remote_ver = tag.trim_start_matches('v').to_string();
    if !is_newer(&remote_ver, CURRENT_VERSION) {
        return Ok(None);
    }

    Ok(Some(ReleaseInfo {
        version: remote_ver,
        tarball_url: Some(format!("{RELEASE_DOWNLOAD_BASE}/{tag}/{ASSET_TARBALL}")),
        sha256_url: Some(format!("{RELEASE_DOWNLOAD_BASE}/{tag}/{ASSET_SHA256}")),
        rpm_url: Some(format!("{RELEASE_DOWNLOAD_BASE}/{tag}/{ASSET_RPM}")),
        rpm_sha256_url: Some(format!("{RELEASE_DOWNLOAD_BASE}/{tag}/{ASSET_RPM_SHA256}")),
    }))
}

fn download_file(url: &str, dest: &Path, proxy_cfg: &ProxyConfig) -> Result<(), String> {
    let status = curl_cmd(proxy_cfg)
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "180",
            "-H",
            "User-Agent: forge-updater",
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .status()
        .map_err(|_| "缺少 curl".to_string())?;

    if !status.success() {
        return Err("下载失败".to_string());
    }
    Ok(())
}

fn download_file_with_progress(
    url: &str,
    dest: &Path,
    proxy_cfg: &ProxyConfig,
    on_progress: &dyn Fn(Option<u8>, DownloadStage),
) -> Result<(), String> {
    let mut child = curl_cmd(proxy_cfg)
        .args([
            "-fSL",
            "--progress-bar",
            "--connect-timeout",
            "10",
            "--max-time",
            "180",
            "-H",
            "User-Agent: forge-updater",
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "缺少 curl".to_string())?;

    if let Some(mut stderr) = child.stderr.take() {
        let mut buf = [0u8; 256];
        let mut line = Vec::with_capacity(128);
        let mut last_pct: Option<u8> = None;
        while let Ok(n) = stderr.read(&mut buf) {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                if b == b'\r' || b == b'\n' {
                    if !line.is_empty() {
                        let text = String::from_utf8_lossy(&line);
                        if let Some(pct) = parse_curl_progress(&text) {
                            let written = fs::metadata(dest).map_or(0, |m| m.len());
                            if (pct < 100 || written > 0) && last_pct != Some(pct) {
                                last_pct = Some(pct);
                                on_progress(Some(pct), DownloadStage::Downloading);
                            }
                        }
                        line.clear();
                    }
                } else if line.len() < 256 {
                    line.push(b);
                }
            }
        }
    }

    let status = child.wait().map_err(|_| "下载异常".to_string())?;
    if !status.success() {
        return Err("下载失败".to_string());
    }
    Ok(())
}

fn parse_curl_progress(line: &str) -> Option<u8> {
    let token = line
        .split_whitespace()
        .rev()
        .find(|tok| tok.ends_with('%'))?;
    let num = token.trim_end_matches('%').parse::<f32>().ok()?;
    if !num.is_finite() {
        return None;
    }
    Some(num.clamp(0.0, 100.0).round() as u8)
}

fn create_private_update_dir(prefix: &str) -> Result<PathBuf, String> {
    let base_tmp = dirs::cache_dir()
        .map(|d| d.join("forge"))
        .unwrap_or_else(std::env::temp_dir);
    let tmp_dir = base_tmp.join(format!("{prefix}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).map_err(|e| format!("临时目录失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_dir, fs::Permissions::from_mode(0o700));
    }
    Ok(tmp_dir)
}

fn download_and_replace_tarball(
    info: &ReleaseInfo,
    proxy_cfg: &ProxyConfig,
    on_progress: &dyn Fn(Option<u8>, DownloadStage),
) -> Result<String, String> {
    let url = info
        .tarball_url
        .as_deref()
        .ok_or_else(|| "Release 缺少 tarball".to_string())?;

    let tmp_dir = create_private_update_dir("update")?;

    let tarball_path = tmp_dir.join(ASSET_TARBALL);
    download_file_with_progress(url, &tarball_path, proxy_cfg, on_progress).inspect_err(|_| {
        let _ = fs::remove_dir_all(&tmp_dir);
    })?;

    on_progress(Some(100), DownloadStage::Verifying);
    let sha_url = info
        .sha256_url
        .as_deref()
        .ok_or_else(|| "Release 缺少 SHA-256 校验文件".to_string())?;
    let sha_path = tmp_dir.join(ASSET_SHA256);
    download_file(sha_url, &sha_path, proxy_cfg).inspect_err(|_| {
        let _ = fs::remove_dir_all(&tmp_dir);
    })?;
    verify_sha256(&tmp_dir, &sha_path).inspect_err(|_| {
        let _ = fs::remove_dir_all(&tmp_dir);
    })?;

    on_progress(Some(100), DownloadStage::Installing);
    let extract_status = Command::new("tar")
        .args(["-xzf"])
        .arg(&tarball_path)
        .args(["-C"])
        .arg(&tmp_dir)
        .arg("forge")
        .status()
        .map_err(|_| "缺少 tar".to_string())?;
    if !extract_status.success() {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err("解压失败".to_string());
    }

    let extracted = tmp_dir.join("forge");
    let current_exe = current_program().map_err(|e| format!("获取路径失败: {e}"))?;
    let parent = current_exe.parent().ok_or_else(|| "无效路径".to_string())?;
    let staged = parent.join(".forge.new");

    fs::copy(&extracted, &staged).map_err(|e| format!("写入新版本失败: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&staged, fs::Permissions::from_mode(0o755));
    }
    fs::rename(&staged, &current_exe).map_err(|e| {
        let _ = fs::remove_file(&staged);
        format!("替换失败: {e}")
    })?;

    let _ = fs::remove_dir_all(&tmp_dir);
    Ok(info.version.clone())
}

fn download_and_install_rpm(
    info: &ReleaseInfo,
    proxy_cfg: &ProxyConfig,
    on_progress: &dyn Fn(Option<u8>, DownloadStage),
) -> Result<String, String> {
    let url = info
        .rpm_url
        .as_deref()
        .ok_or_else(|| "Release 缺少 RPM".to_string())?;
    let tmp_dir = create_private_update_dir("rpm")?;

    let rpm_path = tmp_dir.join(ASSET_RPM);
    download_file_with_progress(url, &rpm_path, proxy_cfg, on_progress).inspect_err(|_| {
        let _ = fs::remove_dir_all(&tmp_dir);
    })?;

    on_progress(Some(100), DownloadStage::Verifying);
    let sha_url = info
        .rpm_sha256_url
        .as_deref()
        .ok_or_else(|| "Release 缺少 RPM 校验文件".to_string())?;
    let sha_path = tmp_dir.join(ASSET_RPM_SHA256);
    download_file(sha_url, &sha_path, proxy_cfg).inspect_err(|_| {
        let _ = fs::remove_dir_all(&tmp_dir);
    })?;
    verify_sha256(&tmp_dir, &sha_path).inspect_err(|_| {
        let _ = fs::remove_dir_all(&tmp_dir);
    })?;

    on_progress(Some(100), DownloadStage::Installing);

    let status = Command::new("pkexec")
        .args(["rpm", "-Uvh", "--force"])
        .arg(&rpm_path)
        .status()
        .or_else(|_| {
            Command::new("sudo")
                .args(["-n", "rpm", "-Uvh", "--force"])
                .arg(&rpm_path)
                .status()
        })
        .map_err(|_| "需要 pkexec 或 sudo 权限".to_string())?;

    let _ = fs::remove_dir_all(&tmp_dir);
    if !status.success() {
        return Err("RPM 安装失败或已取消".to_string());
    }
    Ok(info.version.clone())
}

fn verify_sha256(dir: &Path, sha_file: &Path) -> Result<(), String> {
    let status = Command::new("sha256sum")
        .args(["-c"])
        .arg(sha_file)
        .current_dir(dir)
        .output()
        .map_err(|_| "缺少 sha256sum".to_string())?;

    if !status.status.success() {
        return Err("SHA256 校验失败".to_string());
    }
    Ok(())
}

fn is_newer(remote: &str, local: &str) -> bool {
    parse_semver(remote) > parse_semver(local)
}

fn parse_semver(s: &str) -> (u64, u64, u64) {
    let clean = s
        .trim()
        .trim_start_matches('v')
        .split('-')
        .next()
        .unwrap_or("");
    let mut parts = clean.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// Strips Linux's ` (deleted)` suffix from `/proc/self/exe` after atomic binary replacement.
pub fn current_program() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::ffi::OsStrExt;
        if let Some(path) = exe.as_os_str().as_bytes().strip_suffix(b" (deleted)") {
            let path = Path::new(std::ffi::OsStr::from_bytes(path));
            if !exe.exists() && path.exists() {
                return Ok(path.to_path_buf());
            }
        }
    }
    Ok(exe)
}

pub fn request_relaunch() {
    RELAUNCH_PENDING.store(true, Ordering::Relaxed);
}

pub fn relaunch_after_exit() {
    if !RELAUNCH_PENDING.swap(false, Ordering::Relaxed) {
        return;
    }
    if let Err(err) = spawn_relaunch_waiter() {
        eprintln!("[forge] 无法重启: {err}");
    }
}

#[cfg(unix)]
fn spawn_relaunch_waiter() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;

    let program = current_program()?;
    let script = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.15; done; exec "$2""#;

    Command::new("/bin/sh")
        .args(["-c", script, "sh"])
        .arg(std::process::id().to_string())
        .arg(program)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    Ok(())
}

#[cfg(not(unix))]
fn spawn_relaunch_waiter() -> std::io::Result<()> {
    let program = current_program()?;
    Command::new(program).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_curl_progress_bar_percentages() {
        assert_eq!(parse_curl_progress("########   42.3%"), Some(42));
        assert_eq!(
            parse_curl_progress("##################### 100.0%"),
            Some(100)
        );
        assert_eq!(parse_curl_progress("  0.4%"), Some(0));
        assert_eq!(parse_curl_progress("curl: (22) 404"), None);
    }

    #[test]
    fn compares_semver_cleanly() {
        assert!(is_newer("0.6.1", "0.6.0"));
        assert!(!is_newer("0.6.0", "0.6.0"));
        assert!(!is_newer("0.5.9", "0.6.0"));
    }
}
