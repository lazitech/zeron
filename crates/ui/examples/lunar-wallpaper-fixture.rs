//! Offline native homepage for reviewing a lunar wallpaper.
//! Pass an image path as the first argument or in ZERON_LUNAR_WALLPAPER.
//! ZERON_PALETTE_LIGHT=1 selects light mode; ZERON_LUNAR_COMPACT=1 and
//! ZERON_LUNAR_UHD=1 select compact and UHD window sizes respectively.
//! Set ZERON_WALLPAPER_FOLDER to load a gallery and combine
//! ZERON_LUNAR_GALLERY=1 with ZERON_OPEN_ROUTE=settings/appearance to reveal it.
//! Set ZERON_LUNAR_NO_WALLPAPER=1 to preview the homepage without an image.
//! Set ZERON_LUNAR_SIDEBAR_COLLAPSED=1 to preview with the sidebar closed.
//! ZERON_THEME_DARK and ZERON_THEME_LIGHT select theme variant IDs.
use std::{path::PathBuf, time::Duration};

use anyhow::Context;
use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use serde_json::json;
use zeron_ui::*;

fn main() -> anyhow::Result<()> {
    let source = if std::env::var_os("ZERON_LUNAR_NO_WALLPAPER").is_some() {
        None
    } else {
        Some(
            std::env::var_os("ZERON_LUNAR_WALLPAPER")
                .or_else(|| std::env::args_os().nth(1))
                .map(PathBuf::from)
                .context("Set ZERON_LUNAR_WALLPAPER or pass a wallpaper path")?,
        )
    };
    let runtime = tokio::runtime::Runtime::new()?;
    let _guard = runtime.enter();
    tracing_subscriber::fmt().with_env_filter("warn").init();
    let temp = tempfile::tempdir()?;
    let data = temp.path().to_path_buf();
    eprintln!("Lunar wallpaper preview profile: {}", data.display());

    gpui_platform::application()
        .with_assets(icons::Assets)
        .run(move |cx| {
            gpui_tokio::init(cx);
            gpui_base::init(cx);

            let mut settings = settings::UiSettings::default();
            settings.sidebar_width = 260.0;
            settings.sidebar_collapsed =
                std::env::var_os("ZERON_LUNAR_SIDEBAR_COLLAPSED").is_some();
            settings.theme_selection = zeron_theme::ThemeSelection {
                light: std::env::var("ZERON_THEME_LIGHT")
                    .unwrap_or_else(|_| "tokyo-night-light".into()),
                dark: std::env::var("ZERON_THEME_DARK").unwrap_or_else(|_| "tokyo-night".into()),
            };
            settings.surface = zeron_theme::SurfacePreference::Frosted;
            settings.ascii_earth_enabled = false;
            settings.ascii_earth_live = false;
            settings.wallpaper_folder =
                std::env::var_os("ZERON_WALLPAPER_FOLDER").map(PathBuf::from);
            settings.new_thread_background_effect = settings::NewThreadBackgroundEffect::None;
            settings.wallpaper_theme_colors = false;
            settings.pause_animations_in_background = false;
            settings.reduce_motion = motion::ReduceMotion::Off;
            settings.save(&data).unwrap();
            settings::init(settings.clone(), data.clone(), cx);
            if let Some(source) = source.as_deref() {
                settings::install_new_thread_composer_background(source, cx)
                    .unwrap_or_else(|error| panic!("Could not install wallpaper: {error}"));
            }

            let fonts = typography::register_fonts(cx);
            typography::init(
                settings.ui_font_family.clone(),
                settings.ui_font_size,
                settings.terminal_font_family.clone(),
                settings.terminal_font_size,
                settings.code_font_family.clone(),
                settings.code_font_size,
                fonts,
                cx,
            );
            theme_library::init(data.clone(), cx);
            let mode = if std::env::var_os("ZERON_PALETTE_LIGHT").is_some() {
                appearance::AppearanceMode::Light
            } else {
                appearance::AppearanceMode::Dark
            };
            appearance::init(
                mode,
                settings.theme_selection,
                settings.accent,
                settings.surface,
                cx,
            );
            history::init(
                settings.git_history_columns,
                settings.git_history_column_widths,
                settings.git_history_column_order,
                settings.git_history_author_display,
                cx,
            );
            motion::init(
                settings.reduce_motion,
                settings.pause_animations_in_background,
                cx,
            );
            composer::init(cx, settings.composer_send_behavior);
            terminal::panel::init(cx);
            app_menus::init(cx);

            let chat = |id: &str, title: &str, harness: &str, model: &str| {
                serde_json::from_value(json!({
                    "id": id,
                    "deviceId": "local",
                    "title": title,
                    "archived": false,
                    "createdAt": "2026-10-25T00:00:00Z",
                    "config": {
                        "harness": harness,
                        "model": model,
                        "reasoning": null,
                        "sandbox": "workspace-write"
                    }
                }))
                .unwrap()
            };
            let state = cx.new(|_| {
                let mut state = state::AppState::new();
                state.connection = zeron_proto::view::ConnectionStatus::Ready;
                state.workspace_scope = Some(zeron_proto::WorkspaceScope::Local);
                state.local_device_id = Some("local".into());
                state.devices = vec![
                    serde_json::from_value(json!({
                        "id": "local",
                        "name": "This device",
                        "platform": std::env::consts::OS,
                        "lastSeenAt": null
                    }))
                    .unwrap(),
                ];
                state.chats = vec![
                    chat(
                        "fixture-1",
                        "Review the workspace design",
                        "codex",
                        "gpt-5.5",
                    ),
                    chat(
                        "fixture-2",
                        "Refine composer spacing",
                        "claude-code",
                        "claude-sonnet-4-6",
                    ),
                ];
                state.selected_chat = None;
                state.auto_selected = true;
                state.chats_synced = true;
                state.spaces_synced = true;
                state.no_project = true;
                state
            });
            let boot = EngineBootConfig {
                data_dir: data.clone(),
                ipc_port: 0,
                edge_url: String::new(),
                edge_token: None,
                org_id: None,
                workos_client_id: None,
                default_harness: HarnessId::ClaudeCode,
            };
            let window = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            gpui::point(px(0.0), px(0.0)),
                            if std::env::var_os("ZERON_LUNAR_UHD").is_some() {
                                size(px(3840.0), px(2160.0))
                            } else if std::env::var_os("ZERON_LUNAR_COMPACT").is_some() {
                                size(px(760.0), px(600.0))
                            } else {
                                size(px(1180.0), px(900.0))
                            },
                        ))),
                        titlebar: Some(gpui::TitlebarOptions {
                            title: Some("Zeron Lunar Wallpaper preview".into()),
                            appears_transparent: true,
                            traffic_light_position: Some(gpui::point(px(14.0), px(14.0))),
                        }),
                        app_owns_titlebar_drag: true,
                        window_background: theme::Theme::of(cx).window_background_appearance(),
                        ..Default::default()
                    },
                    |_, cx| cx.new(|cx| shell::Shell::new(state.clone(), boot, cx)),
                )
                .unwrap();
            window
                .update(cx, |_, window, _| {
                    window.set_window_title("Zeron Lunar Wallpaper preview");
                })
                .unwrap();
            if std::env::var_os("ZERON_LUNAR_GALLERY").is_some() {
                cx.spawn(async move |cx| {
                    for _ in 0..300 {
                        cx.background_executor()
                            .timer(Duration::from_millis(100))
                            .await;
                        let ready = window
                            .update(cx, |_, window, cx| {
                                let ready = matches!(
                                    settings::wallpaper_library::current(cx),
                                    settings::wallpaper_library::LibraryView::Ready(_)
                                        | settings::wallpaper_library::LibraryView::Failed(_)
                                );
                                if ready {
                                    settings::search::reveal(
                                        settings::search::SettingId::WallpaperLibrary.into(),
                                        window,
                                    );
                                    window.refresh();
                                }
                                ready
                            })
                            .unwrap_or(false);
                        if ready {
                            break;
                        }
                    }
                })
                .detach();
            }
            appearance::reapply_window_background(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            state.update(cx, |_, cx| cx.notify());
            cx.activate(true);
        });
    Ok(())
}
