//! Exercise Codex goal snapshots through the real desktop Shell.
//! The temporary engine uses an in-memory Codex harness and never runs Codex.
//!
//! cargo run -p zeron-ui --features appshots-fixture --example goal-panel-fixture -- <output-dir> [light] [compact]
//!
//! On Linux, run under xvfb-run with WAYLAND_DISPLAY unset and set
//! ZERON_FIXTURE_GPU_FRAMES to the directory written by Mesa's screenshot
//! layer. Alternatively, ZERON_FIXTURE_X11_CAPTURE=1 enables an Xvfb-only
//! X11 capture, which is rejected if the result is black.

use async_trait::async_trait;
use futures::stream::BoxStream;
use gpui::{AppContext, Bounds, WindowBounds, WindowOptions, px, size};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, GoalSnapshot, HarnessId, Model, ReasoningLevel, RunRequest,
    SteeringMode,
};
use zeron_ui::*;

const CHAT: &str = "goal-panel";
const OBJECTIVE: &str =
    "实现服务的访问记录，记录用户什么时候访问了什么网站、查看了哪些内容，并整理成清晰的报告。";

fn snapshot(status: &str, tokens_used: u64, time_used_seconds: u64) -> GoalSnapshot {
    GoalSnapshot {
        objective: OBJECTIVE.into(),
        status: status.into(),
        tokens_used,
        token_budget: Some(100_000),
        time_used_seconds,
    }
}

struct MockCodex(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl Harness for MockCodex {
    fn id(&self) -> HarnessId {
        HarnessId::Codex
    }
    fn display_name(&self) -> &str {
        "Codex (fixture)"
    }
    fn supports_steering(&self) -> bool {
        false
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        _controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.0.lock().unwrap().push(request.prompt);
        Ok(Box::pin(futures::stream::iter(vec![Ok(
            AgentEvent::Done {
                status: DoneStatus::Completed,
                result: None,
                error: None,
                session_id: None,
            },
        )])))
    }
}

async fn pause(cx: &mut gpui::AsyncApp, ms: u64) {
    cx.background_executor()
        .timer(Duration::from_millis(ms))
        .await;
}

async fn settle(window: gpui::AnyWindowHandle, cx: &mut gpui::AsyncApp, ms: u64, compact: bool) {
    #[cfg(target_os = "linux")]
    if std::env::var_os("ZERON_FIXTURE_GPU_FRAMES").is_some() {
        let (width, height) = if compact {
            (960., 720.)
        } else {
            (1400., 1000.)
        };
        for frame in 0..(ms / 100) {
            let _ = window.update(cx, |_, w, _| {
                if frame == 0 {
                    w.activate_window();
                }
                w.resize(size(px(width + (frame % 2) as f32), px(height)));
            });
            pause(cx, 100).await;
        }
        return;
    }
    let _ = (window, compact);
    pause(cx, ms).await;
}

fn capture(
    window: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
    path: PathBuf,
) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        window.update(cx, |_, w, cx| {
            w.draw(cx).clear();
            w.render_to_image()?.save(path)?;
            Ok(())
        })?
    }
    #[cfg(target_os = "linux")]
    {
        window.update(cx, |_, w, cx| w.draw(cx).clear())?;
        if let Some(directory) = std::env::var_os("ZERON_FIXTURE_GPU_FRAMES") {
            let mut frames: Vec<_> = std::fs::read_dir(directory)?
                .flatten()
                .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "png"))
                .filter_map(|entry| {
                    let modified = entry.metadata().ok()?.modified().ok()?;
                    Some((modified, entry.path()))
                })
                .collect();
            frames.sort_unstable_by(|a, b| b.0.cmp(&a.0));
            for (_, frame) in frames {
                if let Ok(image) = image::open(frame)
                    && image_is_visible(&image)
                {
                    image.save(&path)?;
                    return Ok(());
                }
            }
            anyhow::bail!("no visible Mesa GPU frame found");
        }
        anyhow::ensure!(
            std::env::var("ZERON_FIXTURE_X11_CAPTURE").as_deref() == Ok("1"),
            "Linux capture requires ZERON_FIXTURE_X11_CAPTURE=1 under xvfb-run"
        );
        anyhow::ensure!(
            !std::env::var("WAYLAND_DISPLAY").is_ok_and(|value| !value.is_empty()),
            "Linux capture requires WAYLAND_DISPLAY to be unset"
        );
        let display = std::env::var("DISPLAY")?;
        let server = display.split('.').next().unwrap_or("");
        anyhow::ensure!(
            server.strip_prefix(':').is_some_and(
                |number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            ),
            "Linux capture requires a local Xvfb display"
        );
        let is_xvfb = std::fs::read_dir("/proc")?.flatten().any(|entry| {
            let dir = entry.path();
            let Ok(name) = std::fs::read_to_string(dir.join("comm")) else {
                return false;
            };
            if name.trim() != "Xvfb" {
                return false;
            }
            let Ok(cmdline) = std::fs::read(dir.join("cmdline")) else {
                return false;
            };
            cmdline.split(|byte| *byte == 0).nth(1) == Some(server.as_bytes())
        });
        anyhow::ensure!(is_xvfb, "refusing to capture a display not owned by Xvfb");
        let status = std::process::Command::new("/usr/bin/import")
            .args(["-window", "root"])
            .arg(&path)
            .status()?;
        anyhow::ensure!(status.success(), "ImageMagick capture failed: {status}");
        anyhow::ensure!(
            image_is_visible(&image::open(&path)?),
            "X11 capture was black"
        );
        Ok(())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = (window, cx, path);
        anyhow::bail!("fixture screenshots are supported on macOS and Linux/Xvfb")
    }
}

#[cfg(target_os = "linux")]
fn image_is_visible(image: &image::DynamicImage) -> bool {
    let rgb = image.to_rgb8();
    let sums = rgb.pixels().fold([0u64; 3], |mut sums, pixel| {
        for (sum, value) in sums.iter_mut().zip(pixel.0) {
            *sum += u64::from(value);
        }
        sums
    });
    let pixels = u64::from(rgb.width()) * u64::from(rgb.height());
    pixels > 0 && sums.into_iter().any(|sum| sum > 3 * pixels)
}

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter("warn").init();
    let args: Vec<_> = std::env::args().skip(1).collect();
    let out = PathBuf::from(args.first().expect("output directory"));
    let light = args.iter().any(|arg| arg == "light");
    let compact = args.iter().any(|arg| arg == "compact");
    std::fs::create_dir_all(&out)?;
    let temp = tempfile::tempdir()?;
    let runtime = tokio::runtime::Runtime::new()?;
    let registry = zeron_engine::default_registry();
    let received = Arc::new(Mutex::new(Vec::new()));
    registry.register(Arc::new(MockCodex(received.clone())));
    let core = Arc::new(runtime.block_on(async {
        zeron_engine::EngineCore::assemble(
            &temp.path().join("engine"),
            Arc::new(registry),
            HarnessId::Codex,
            None,
        )
    })?);
    let config: zeron_proto::ChatConfig = serde_json::from_value(json!({
        "harness": "codex", "model": "mock-1", "reasoning": null, "sandbox": "workspace-write"
    }))?;
    core.workspace.create_chat(
        CHAT,
        None,
        Some(&core.device_id),
        Some(config),
        Some(temp.path().to_string_lossy().into_owned()),
    )?;
    core.workspace.rename_chat(CHAT, "Goal panel fixture")?;
    runtime.block_on(async {
        let chat = core.doc_host.open(CHAT)?;
        chat.doc()
            .update_goal_snapshot(Some(&snapshot("active", 12_345, 185)))?;
        anyhow::Ok(())
    })?;
    let ipc_port = std::net::TcpListener::bind("127.0.0.1:0")?
        .local_addr()?
        .port();
    let data = temp.path().join("ui");
    std::fs::create_dir(&data)?;
    let _ipc = runtime.block_on(zeron_engine::serve_ipc(ipc_port, &data, core.rpc_service()))?;
    let boot = EngineBootConfig {
        data_dir: data.clone(),
        ipc_port,
        edge_url: String::new(),
        edge_token: None,
        org_id: None,
        workos_client_id: None,
        default_harness: HarnessId::Codex,
    };
    let handle = runtime.block_on(state::EngineHandle::bootstrap(boot.clone()))?;
    let chats = core.workspace.read_chats()?;
    let device = core.device_id.clone();
    let engine = core.clone();
    let tokio_handle = runtime.handle().clone();

    gpui_platform::application().with_assets(icons::Assets).run(move |cx| {
        gpui_tokio::init(cx);
        gpui_base::init(cx);
        let mut settings = settings::UiSettings::default();
        settings.sidebar_collapsed = compact;
        settings::init(settings.clone(), data.clone(), cx);
        let fonts = typography::register_fonts(cx);
        typography::init(settings.ui_font_family.clone(), settings.ui_font_size,
            settings.terminal_font_family.clone(), settings.terminal_font_size,
            settings.code_font_family.clone(), settings.code_font_size, fonts, cx);
        theme_library::init(data.clone(), cx);
        appearance::init(if light { appearance::AppearanceMode::Light } else { appearance::AppearanceMode::Dark }, settings.theme_selection,
            settings.accent, settings.surface, cx);
        history::init(settings.git_history_columns, settings.git_history_column_widths,
            settings.git_history_column_order, settings.git_history_author_display, cx);
        composer::init(cx, settings.composer_send_behavior);
        terminal::panel::init(cx);
        app_menus::init(cx);
        let state = cx.new(|_| {
            let mut s = state::AppState::new();
            s.fixture_attachment_engine(handle);
            s.connection = zeron_proto::view::ConnectionStatus::Ready;
            s.workspace_scope = Some(zeron_proto::WorkspaceScope::Development);
            s.local_device_id = Some(device.clone());
            s.devices = vec![serde_json::from_value(json!({"id": device, "name": "This device",
                "platform": std::env::consts::OS, "lastSeenAt": null})).unwrap()];
            s.chats = chats;
            s.auto_selected = true;
            s.chats_synced = true;
            s.spaces_synced = true;
            s.no_project = true;
            s
        });
        let window = cx.open_window(WindowOptions {
            window_background: theme::Theme::of(cx).window_background_appearance(),
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                gpui::point(px(40.), px(40.)),
                if compact { size(px(960.), px(720.)) } else { size(px(1400.), px(1000.)) }))),
            ..Default::default()
        }, |_, cx| cx.new(|cx| shell::Shell::new(state.clone(), boot, cx))).unwrap();
        state.update(cx, |s, cx| s.select_chat(Some(CHAT.into()), cx));
        cx.activate(true);
        cx.spawn(async move |cx| {
            // Wait for the engine's watch to deliver the full snapshot before
            // taking a screenshot; the fixture does not synthesize UI state.
            async fn wait_for_snapshot(
                state: &gpui::Entity<state::AppState>,
                cx: &mut gpui::AsyncApp,
                expected: Option<GoalSnapshot>,
            ) {
                for _ in 0..100 {
                    let current = state.update(cx, |state, _| state.goal_snapshot.clone());
                    if current == expected {
                        return;
                    }
                    pause(cx, 100).await;
                }
                panic!("goal snapshot was not delivered: {expected:?}");
            }

            let active = snapshot("active", 12_345, 185);
            let paused = snapshot("paused", 67_890, 3_725);
            wait_for_snapshot(&state, cx, Some(active.clone())).await;
            window.update(cx, |shell, _, cx| shell.fixture_open_goal(cx)).expect("show session info");
            let typed_window = window;
            let window = window.into();
            settle(window, cx, 1800, compact).await;
            assert!(typed_window.update(cx, |shell, _, cx| shell.fixture_goal_card_visible(cx)).unwrap());
            assert!(!typed_window.update(cx, |shell, _, cx| shell.fixture_goal_surface_open(cx)).unwrap());
            capture(window, cx, out.join("active.png")).expect("capture active goal");

            {
                let _tokio = tokio_handle.enter();
                let chat = engine.doc_host.open(CHAT).expect("open chat");
                chat.doc().update_goal_snapshot(Some(&paused)).expect("pause goal");
            }
            wait_for_snapshot(&state, cx, Some(paused.clone())).await;
            settle(window, cx, 900, compact).await;
            assert!(typed_window.update(cx, |shell, _, cx| shell.fixture_goal_card_visible(cx)).unwrap());
            assert!(!typed_window.update(cx, |shell, _, cx| shell.fixture_goal_surface_open(cx)).unwrap());
            capture(window, cx, out.join("paused.png")).expect("capture paused goal");

            let mut long = snapshot("active", 42_000, 600);
            long.objective = "月".repeat(4_000);
            {
                let _tokio = tokio_handle.enter();
                let chat = engine.doc_host.open(CHAT).expect("open chat");
                chat.doc().update_goal_snapshot(Some(&long)).expect("set long goal");
            }
            wait_for_snapshot(&state, cx, Some(long)).await;
            settle(window, cx, 900, compact).await;
            assert!(typed_window.update(cx, |shell, _, cx| shell.fixture_goal_card_visible(cx)).unwrap());
            assert!(!typed_window.update(cx, |shell, _, cx| shell.fixture_goal_surface_open(cx)).unwrap());
            capture(window, cx, out.join("long.png")).expect("capture long goal");

            {
                let _tokio = tokio_handle.enter();
                let chat = engine.doc_host.open(CHAT).expect("open chat");
                chat.doc().update_goal_snapshot(None).expect("clear goal");
            }
            wait_for_snapshot(&state, cx, None).await;
            settle(window, cx, 900, compact).await;
            assert!(!typed_window.update(cx, |shell, _, cx| shell.fixture_goal_card_visible(cx)).unwrap());
            assert!(!typed_window.update(cx, |shell, _, cx| shell.fixture_goal_surface_open(cx)).unwrap());
            capture(window, cx, out.join("cleared.png")).expect("capture cleared goal");
            let log = format!("active snapshot delivered: true\npaused snapshot delivered: true\nlong snapshot delivered: true\ncleared snapshot delivered: true\ncard visibility verified: true\nsurface stayed closed: true\nactive: {active:?}\npaused: {paused:?}\n");
            std::fs::write(out.join("result.txt"), &log).expect("write result");
            println!("PASS\n{log}");
            drop(state);
            let _ = window.update(cx, |_, w, cx| {
                w.disable_focus();
                w.draw(cx).clear();
            });
            pause(cx, 100).await;
            let _ = window.update(cx, |_, w, cx| w.draw(cx).clear());
            let _ = window.update(cx, |_, w, _| w.remove_window());
            pause(cx, 100).await;
            cx.update(|cx| cx.quit());
        }).detach();
    });
    runtime.block_on(core.shutdown());
    Ok(())
}
