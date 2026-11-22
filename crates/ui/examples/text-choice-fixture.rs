//! Exercise a text-only Codex choice through the real desktop composer.
//! The temporary engine uses an in-memory Codex harness and never runs Codex.
//!
//! cargo run -p zeron-ui --features appshots-fixture --example text-choice-fixture -- <output-dir> [light] [compact]
//!
//! On Linux, run under xvfb-run with WAYLAND_DISPLAY unset and set
//! ZERON_FIXTURE_GPU_FRAMES to the directory written by Mesa's screenshot
//! layer. Alternatively, ZERON_FIXTURE_X11_CAPTURE=1 enables an Xvfb-only
//! X11 capture, which is rejected if the result is black.

use async_trait::async_trait;
use futures::stream::BoxStream;
use gpui::{
    AppContext, Bounds, KeyDownEvent, Keystroke, PlatformInput, WindowBounds, WindowOptions, px,
    size,
};
use serde_json::json;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use zeron_doc::{
    MessagePart, MessageRole, MessageStatus, SessionCommandPayload, SessionMessageEntry,
};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode,
};
use zeron_ui::*;

const CHAT: &str = "text-choice";
const ANSWER: &str = "general_pickup，55 个布局";
const QUESTION: &str = "我准备按最近完整的“六任务 × 布局 0–9，共 60 回合”批次重评。你说的“上一轮”是指哪一组？\n\n- 六任务，共 60 回合\n- general_pickup，55 个布局\n- 仅叠碗，布局 0";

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
            (640., 720.)
        } else {
            (1200., 1000.)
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

fn press(window: gpui::AnyWindowHandle, cx: &mut gpui::AsyncApp, key: &str) {
    let keystroke = Keystroke::parse(key).expect("keystroke");
    let _ = window.update(cx, |_, w, cx| {
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        );
    });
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
    core.workspace.rename_chat(CHAT, "Text choice fixture")?;
    runtime.block_on(async {
        let chat = core.doc_host.open(CHAT)?;
        chat.doc().push_message(&SessionMessageEntry {
            id: "question".into(),
            role: MessageRole::Assistant,
            parts: vec![MessagePart::Text {
                id: "text".into(),
                text: QUESTION.into(),
            }],
            created_at: 1_788_900_000_000,
            device_id: core.device_id.clone(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
        })?;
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
        let settings = settings::UiSettings::default();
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
                if compact { size(px(640.), px(720.)) } else { size(px(1200.), px(1000.)) }))),
            ..Default::default()
        }, |_, cx| cx.new(|cx| shell::Shell::new(state.clone(), boot, cx))).unwrap();
        state.update(cx, |s, cx| s.select_chat(Some(CHAT.into()), cx));
        drop(state);
        cx.activate(true);
        cx.spawn(async move |cx| {
            let window = window.into();
            settle(window, cx, 3000, compact).await;
            capture(window, cx, out.join("panel.png")).expect("capture panel");
            press(window, cx, "2");
            settle(window, cx, 500, compact).await;
            capture(window, cx, out.join("selected.png")).expect("capture selection");
            press(window, cx, "enter");
            settle(window, cx, 3000, compact).await;
            capture(window, cx, out.join("submitted.png")).expect("capture submission");
            let commands = {
                let _tokio = tokio_handle.enter();
                let chat = engine.doc_host.open(CHAT).expect("open chat");
                chat.doc().read_commands().expect("read commands")
            };
            let sent = commands.iter().any(|command| matches!(&command.payload,
                SessionCommandPayload::Run { request, .. } if request.prompt == ANSWER));
            let wrong = commands.iter().any(|command| matches!(&command.payload,
                SessionCommandPayload::RespondInput { .. }));
            let delivered = received.lock().unwrap().iter().any(|prompt| prompt == ANSWER);
            let log = format!("commands: {commands:#?}\nsent expected prompt: {sent}\ndelivered to mock Codex: {delivered}\nunexpected RespondInput: {wrong}\n");
            std::fs::write(out.join("result.txt"), &log).expect("write result");
            if !sent || !delivered || wrong { eprintln!("FAIL\n{log}"); std::process::exit(1); }
            println!("PASS\n{log}");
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
