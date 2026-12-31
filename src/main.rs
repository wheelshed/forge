mod app;
mod color_scheme;
mod config;
mod fonts;
mod install;
mod keys;
mod panes;
mod proxy;
mod pty;
mod render;
mod theme;
mod updater;
mod workspace;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11;

use std::fs::File;
use std::io::BufWriter;
use std::path::PathBuf;

use cpui_render::Renderer;

use crate::config::Config;
use crate::fonts::build_font_set;
use crate::render::{ContextMenu, ContextMenuKind, RenderState, SettingsPage, draw_window};
use crate::theme::ThemeMode;
use crate::updater::{CURRENT_VERSION, UpdateState};
use crate::workspace::Workspace;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => {
                println!("forge {CURRENT_VERSION}");
                return;
            }
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--install" => {
                if let Err(err) = install::run_install() {
                    eprintln!("[forge] 安装失败: {err}");
                    std::process::exit(1);
                }
                return;
            }
            "--uninstall" => {
                if let Err(err) = install::run_uninstall() {
                    eprintln!("[forge] 卸载失败: {err}");
                    std::process::exit(1);
                }
                return;
            }
            "--dump-screenshot" => {
                let Some(out) = args.get(i + 1) else {
                    eprintln!("用法: forge --dump-screenshot <output.png> [--theme dark|light] [--settings [general|themes|terminal|shortcuts]] [--menu]");
                    std::process::exit(2);
                };
                let mut theme = ThemeMode::Dark;
                let mut theme_id: Option<String> = None;
                let mut settings = false;
                let mut settings_page = SettingsPage::Themes;
                let mut show_menu = false;
                let mut collapsed = false;
                let mut j = i + 2;
                while j < args.len() {
                    match args[j].as_str() {
                        "--theme" => {
                            if let Some(v) = args.get(j + 1) {
                                theme = match v.as_str() {
                                    "light" => ThemeMode::Light,
                                    _ => ThemeMode::Dark,
                                };
                                j += 1;
                            }
                        }
                        "--theme-id" => {
                            if let Some(v) = args.get(j + 1) {
                                theme_id = Some(v.clone());
                                j += 1;
                            }
                        }
                        "--settings" => {
                            settings = true;
                            if let Some(next) = args.get(j + 1)
                                && !next.starts_with("--")
                            {
                                settings_page = match next.as_str() {
                                    "general" => SettingsPage::General,
                                    "terminal" => SettingsPage::Terminal,
                                    "shortcuts" => SettingsPage::Shortcuts,
                                    _ => SettingsPage::Themes,
                                };
                                j += 1;
                            }
                        }
                        "--menu" => show_menu = true,
                        "--collapsed" => collapsed = true,
                        _ => {}
                    }
                    j += 1;
                }
                if let Err(err) = dump_screenshot(
                    PathBuf::from(out),
                    theme,
                    theme_id.as_deref(),
                    settings,
                    settings_page,
                    show_menu,
                    collapsed,
                ) {
                    eprintln!("[forge] 截屏失败: {err}");
                    std::process::exit(1);
                }
                return;
            }
            _ => {}
        }
        i += 1;
    }

    if let Err(err) = app::run() {
        eprintln!("[forge] {err}");
        std::process::exit(1);
    }
    updater::relaunch_after_exit();
}

fn print_help() {
    println!(
        "forge {CURRENT_VERSION}\n\
         \n\
         用法:\n\
         \x20 forge                                 启动终端\n\
         \x20 forge --install                       安装到 ~/.local/bin 并注册桌面入口\n\
         \x20 forge --uninstall                     移除本地安装\n\
         \x20 forge --version                       显示版本号\n\
         \x20 forge --dump-screenshot <out.png>     导出 2× 离屏渲染截图（--theme dark|light --settings）"
    );
}

fn dump_screenshot(
    out: PathBuf,
    mode: ThemeMode,
    theme_id: Option<&str>,
    settings_open: bool,
    settings_page: SettingsPage,
    show_menu: bool,
    collapsed: bool,
) -> Result<(), String> {
    let mut config = Config {
        theme: mode,
        sidebar_visible: !collapsed,
        ..Config::default()
    };
    if let Some(id) = theme_id {
        if mode == ThemeMode::Light {
            config.light_theme = id.to_string();
        } else {
            config.dark_theme = id.to_string();
        }
    }
    let fonts = build_font_set(&config.font_family);
    let system_dark = mode != ThemeMode::Light;
    let theme = config.active_theme(system_dark);
    let ws = Workspace::demo_for_screenshot();
    let demo_fonts = vec![
        "Maple Mono NF CN".to_string(),
        "Sarasa Mono SC".to_string(),
        "LXGW WenKai Mono".to_string(),
        "SF Mono".to_string(),
        "Menlo".to_string(),
    ];
    let menu = show_menu.then_some(ContextMenu {
        x: 136.0,
        y: 88.0,
        kind: ContextMenuKind::Tab(0),
    });

    let (w, h, scale) = (1120.0, 720.0, 2.0);
    let mut renderer = Renderer::offscreen_with(w, h, scale, theme.sidebar, &fonts)
        .map_err(|e| format!("初始化离屏渲染器失败: {e}"))?;

    let state = RenderState {
        workspace: &ws,
        tabs: Default::default(),
        config: &config,
        theme,
        update_state: &UpdateState::UpToDate,
        supports_silent_auto: true,
        hover_pos: None,
        cursor_visible: true,
        preedit: "",
        preedit_caret: 0,
        settings_open,
        settings_page,
        system_dark,
        mono_fonts: &demo_fonts,
        font_list_scroll: 0.0,
        context_menu: menu.as_ref(),
        window_focused: true,
    };

    renderer.draw(|frame| {
        let _ = draw_window(frame, &state);
    });

    let snap = renderer
        .snapshot()
        .ok_or_else(|| "离屏渲染器未产生帧快照".to_string())?;
    let (pw, ph) = (snap.width, snap.height);
    let mut rgba = Vec::with_capacity((pw * ph * 4) as usize);
    for &px in &snap.pixels {
        let a = ((px >> 24) & 0xff) as u8;
        let r = ((px >> 16) & 0xff) as u8;
        let g = ((px >> 8) & 0xff) as u8;
        let b = (px & 0xff) as u8;
        rgba.extend_from_slice(&[r, g, b, a]);
    }

    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = File::create(&out).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), pw, ph);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    println!("Saved {}x{} screenshot to {}", pw, ph, out.display());
    Ok(())
}
