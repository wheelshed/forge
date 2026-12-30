//! Linux installation (`--install` / `--uninstall`) and install-mode detection for self-updates.
//! Adapted from Flint (`wheelshed/flint`).

use std::fs;
use std::path::Path;

const DESKTOP_ID: &str = "io.github.wheelshed.forge.desktop";
const ICON_NAME: &str = "io.github.wheelshed.forge";
const DESKTOP_TEMPLATE: &str = include_str!("../packaging/io.github.wheelshed.forge.desktop");
const ICON_SVG: &str = include_str!("../assets/icons/io.github.wheelshed.forge.svg");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    UserWritable,
    SystemPackage,
}

pub fn detect_install_kind() -> InstallKind {
    let Ok(exe) = crate::updater::current_program() else {
        return InstallKind::UserWritable;
    };
    let s = exe.to_string_lossy();
    if s.starts_with("/usr/") || s.starts_with("/opt/") {
        return InstallKind::SystemPackage;
    }
    if let Some(dir) = exe.parent() {
        let probe = dir.join(".forge-write-probe");
        if fs::write(&probe, b"").is_ok() {
            let _ = fs::remove_file(&probe);
            return InstallKind::UserWritable;
        }
    }
    InstallKind::SystemPackage
}

pub fn run_install() -> Result<(), String> {
    let home = dirs::home_dir().ok_or("无法获取 HOME 目录")?;
    let bin_dir = home.join(".local/bin");
    let target_bin = bin_dir.join("forge");
    fs::create_dir_all(&bin_dir).map_err(|e| format!("创建目录失败: {e}"))?;

    let current = std::env::current_exe().map_err(|e| format!("获取当前路径失败: {e}"))?;
    let same_file = fs::canonicalize(&current).ok() == fs::canonicalize(&target_bin).ok();
    if !same_file {
        let tmp = target_bin.with_extension("install.tmp");
        fs::copy(&current, &tmp).map_err(|e| format!("复制二进制失败: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755));
        }
        fs::rename(&tmp, &target_bin).map_err(|e| format!("安装二进制失败: {e}"))?;
    }

    let apps_dir = home.join(".local/share/applications");
    let icons_dir = home.join(".local/share/icons/hicolor/scalable/apps");
    fs::create_dir_all(&apps_dir).map_err(|e| format!("创建桌面项目录失败: {e}"))?;
    fs::create_dir_all(&icons_dir).map_err(|e| format!("创建图标目录失败: {e}"))?;

    let desktop_path = apps_dir.join(DESKTOP_ID);
    let icon_path = icons_dir.join(format!("{ICON_NAME}.svg"));
    let desktop = DESKTOP_TEMPLATE.replace("Exec=forge", &format!("Exec={}", target_bin.display()));
    fs::write(&desktop_path, desktop).map_err(|e| format!("写入 .desktop 失败: {e}"))?;
    fs::write(&icon_path, ICON_SVG).map_err(|e| format!("写入图标失败: {e}"))?;

    refresh_desktop_caches(&apps_dir, &home.join(".local/share/icons/hicolor"));

    println!("Forge 已安装到 {}", target_bin.display());
    println!("  应用菜单: {}", desktop_path.display());
    println!("  应用图标: {}", icon_path.display());
    Ok(())
}

pub fn run_uninstall() -> Result<(), String> {
    let home = dirs::home_dir().ok_or("无法获取 HOME 目录")?;
    let targets = [
        home.join(".local/bin/forge"),
        home.join(".local/share/applications").join(DESKTOP_ID),
        home.join(".local/share/icons/hicolor/scalable/apps")
            .join(format!("{ICON_NAME}.svg")),
    ];
    for p in targets {
        if p.exists() {
            let _ = fs::remove_file(&p);
        }
    }
    println!("Forge 已卸载（配置文件保留在 ~/.config/forge/config.toml）。");
    Ok(())
}

fn refresh_desktop_caches(apps_dir: &Path, icon_theme: &Path) {
    let _ = std::process::Command::new("update-desktop-database")
        .arg(apps_dir)
        .status();
    let _ = std::process::Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(icon_theme)
        .status();
}
