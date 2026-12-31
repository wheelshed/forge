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
use crate::updater::{CURRENT_VERSION, DownloadStage, ReleaseInfo, UpdateState};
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
                    eprintln!("用法: forge --dump-screenshot <output.png> [--theme dark|light] [--settings [general|themes|terminal]] [--menu]");
                    std::process::exit(2);
                };
                let mut theme = ThemeMode::Dark;
                let mut theme_id: Option<String> = None;
                let mut settings = false;
                let mut settings_page = SettingsPage::Themes;
                let mut menu_mode: Option<&str> = None;
                let mut collapsed = false;
                let mut single_pane = false;
                let mut scrolled = false;
                let mut hover_pos: Option<(f32, f32)> = None;
                let mut update_demo: Option<String> = None;
                let mut font_dropdown = false;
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
                                    _ => SettingsPage::Themes,
                                };
                                j += 1;
                            }
                        }
                        "--menu" => menu_mode = Some("tab"),
                        "--menu-pane" => menu_mode = Some("pane"),
                        "--collapsed" => collapsed = true,
                        "--single" => single_pane = true,
                        "--scrolled" => scrolled = true,
                        "--hover" => {
                            if let Some(v) = args.get(j + 1)
                                && let Some((xs, ys)) = v.split_once(',')
                                && let (Ok(x), Ok(y)) = (xs.parse::<f32>(), ys.parse::<f32>())
                            {
                                hover_pos = Some((x, y));
                                j += 1;
                            }
                        }
                        "--update-state" => {
                            if let Some(v) = args.get(j + 1) {
                                update_demo = Some(v.clone());
                                j += 1;
                            }
                        }
                        "--font-dropdown" => font_dropdown = true,
                        _ => {}
                    }
                    j += 1;
                }
                if let Err(err) = dump_screenshot(ScreenshotOpts {
                    out: PathBuf::from(out),
                    mode: theme,
                    theme_id: theme_id.as_deref(),
                    settings_open: settings,
                    settings_page,
                    menu_mode,
                    collapsed,
                    single_pane,
                    scrolled,
                    hover_pos,
                    update_demo: update_demo.as_deref(),
                    font_dropdown,
                }) {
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

struct ScreenshotOpts<'a> {
    out: PathBuf,
    mode: ThemeMode,
    theme_id: Option<&'a str>,
    settings_open: bool,
    settings_page: SettingsPage,
    menu_mode: Option<&'a str>,
    collapsed: bool,
    single_pane: bool,
    scrolled: bool,
    hover_pos: Option<(f32, f32)>,
    update_demo: Option<&'a str>,
    font_dropdown: bool,
}

fn dump_screenshot(opts: ScreenshotOpts<'_>) -> Result<(), String> {
    let mut config = Config {
        theme: opts.mode,
        sidebar_visible: !opts.collapsed,
        ..Config::default()
    };
    if let Some(id) = opts.theme_id {
        if opts.mode == ThemeMode::Light {
            config.light_theme = id.to_string();
        } else {
            config.dark_theme = id.to_string();
        }
    }
    let fonts = build_font_set(&config.font_family);
    let system_dark = opts.mode != ThemeMode::Light;
    let theme = config.active_theme(system_dark);
    let ws = if opts.single_pane {
        Workspace::demo_single_pane_for_screenshot()
    } else {
        Workspace::demo_for_screenshot()
    };
    if opts.scrolled
        && let Some(pane) = ws.active_pane()
    {
        pane.scroll_lines(10);
    }
    let demo_fonts = vec![
        "Maple Mono NF CN".to_string(),
        "Sarasa Mono SC".to_string(),
        "LXGW WenKai Mono".to_string(),
        "SF Mono".to_string(),
        "Menlo".to_string(),
    ];
    let menu = match opts.menu_mode {
        Some("tab") => Some(ContextMenu {
            x: 136.0,
            y: 96.0,
            kind: ContextMenuKind::Tab(0),
        }),
        Some("pane") => ws.active_pane_id().map(|id| ContextMenu {
            x: 420.0,
            y: 180.0,
            kind: ContextMenuKind::Pane(id),
        }),
        _ => None,
    };

    let (w, h, scale) = (1120.0, 720.0, 2.0);
    let mut renderer = Renderer::offscreen_with(w, h, scale, theme.sidebar, &fonts)
        .map_err(|e| format!("初始化离屏渲染器失败: {e}"))?;

    let demo_update = match opts.update_demo {
        Some("available") => UpdateState::Available(ReleaseInfo {
            version: "0.8.0".to_string(),
            tarball_url: None,
            sha256_url: None,
            rpm_url: None,
            rpm_sha256_url: None,
        }),
        Some("downloading") => UpdateState::Downloading {
            version: "0.8.0".to_string(),
            progress: Some(64),
            stage: DownloadStage::Downloading,
        },
        Some("ready") => UpdateState::ReadyToRestart("0.8.0".to_string()),
        Some("error") => UpdateState::Error("下载失败".to_string()),
        _ => UpdateState::UpToDate,
    };

    let state = RenderState {
        workspace: &ws,
        tabs: Default::default(),
        config: &config,
        theme,
        update_state: &demo_update,
        supports_silent_auto: true,
        hover_pos: opts.hover_pos,
        cursor_visible: true,
        preedit: "",
        preedit_caret: 0,
        settings_open: opts.settings_open,
        settings_page: opts.settings_page,
        system_dark,
        mono_fonts: &demo_fonts,
        proxy_summary: Some("系统代理 · http://127.0.0.1:7897"),
        font_dropdown_open: opts.font_dropdown,
        font_list_scroll: 0.0,
        context_menu: menu.as_ref(),
        window_focused: true,
        window_maximized: false,
        dragging_scrollbar: None,
        dragging_sidebar: false,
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

    if let Some(parent) = opts.out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = File::create(&opts.out).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), pw, ph);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    println!("Saved {}x{} screenshot to {}", pw, ph, opts.out.display());
    Ok(())
}
