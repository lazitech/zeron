//! Device-local cloud map and bounded worker for the homepage globe.
use base64::Engine as _;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use zgx_script::{ScriptHost, Value};

const URL: &str = "https://clouds.matteason.co.uk/images/1024x512/earth.jpg";
const REFRESH: i64 = 3 * 60 * 60;
const RETRY: i64 = 15 * 60;
const MAX_IMAGE: usize = 1024 * 1024;
const MAX_CACHE: u64 = 2 * 1024 * 1024;
const IMAGE_KEY: &str = "ascii-earth";
static TEMP_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    retrieved_at: String,
    last_modified: Option<String>,
    image: String,
}
impl Snapshot {
    fn decode(&self) -> Result<image::RgbImage, String> {
        DateTime::parse_from_rfc3339(&self.retrieved_at).map_err(|e| e.to_string())?;
        if self.image.len() > MAX_IMAGE * 4 / 3 + 4 {
            return Err("image too large".into());
        }
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(&self.image)
            .map_err(|e| e.to_string())?;
        crate::ascii_earth_renderer::decode_texture(&bytes)
    }
    fn remaining(&self, now: DateTime<Utc>) -> i64 {
        let age = DateTime::parse_from_rfc3339(&self.retrieved_at)
            .ok()
            .map(|v| (now - v.with_timezone(&Utc)).num_seconds())
            .filter(|v| *v >= 0)
            .unwrap_or(REFRESH);
        (REFRESH - age).max(0)
    }
}
fn cache_path(data: &Path) -> PathBuf {
    data.join("cache/ascii-earth.json")
}
fn restore(data: Option<&Path>) -> Result<(Snapshot, image::RgbImage, bool), String> {
    if let Some(path) = data.map(cache_path) {
        if std::fs::metadata(&path).is_ok_and(|m| m.len() <= MAX_CACHE) {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(snapshot) = serde_json::from_slice::<Snapshot>(&bytes) {
                    if let Ok(image) = snapshot.decode() {
                        return Ok((snapshot, image, false));
                    }
                }
            }
        }
    }
    let metadata: serde_json::Value =
        serde_json::from_str(include_str!("../assets/earth/snapshot.json"))
            .map_err(|e| e.to_string())?;
    let snapshot = Snapshot {
        retrieved_at: metadata["retrievedAt"]
            .as_str()
            .ok_or("missing snapshot date")?
            .to_owned(),
        last_modified: metadata["lastModified"].as_str().map(str::to_owned),
        image: base64::engine::general_purpose::STANDARD
            .encode(include_bytes!("../assets/earth/earth.jpg")),
    };
    let image = snapshot.decode()?;
    Ok((snapshot, image, true))
}
fn save(data: &Path, snapshot: &Snapshot) -> Result<(), String> {
    let path = cache_path(data);
    std::fs::create_dir_all(path.parent().ok_or("missing cache directory")?)
        .map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        std::fs::write(
            &tmp,
            serde_json::to_vec(snapshot).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}
fn download() -> Result<(Snapshot, image::RgbImage), String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(10))
        .build();
    let response = agent.get(URL).call().map_err(|e| e.to_string())?;
    let last_modified = response.header("Last-Modified").map(str::to_owned);
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_IMAGE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_IMAGE {
        return Err("image too large".into());
    }
    let snapshot = Snapshot {
        retrieved_at: Utc::now().to_rfc3339(),
        last_modified,
        image: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let image = snapshot.decode()?;
    Ok((snapshot, image))
}
#[derive(Default)]
struct State {
    snapshot: Option<Snapshot>,
    texture: Option<Arc<image::RgbImage>>,
    bundled: bool,
    error: bool,
    cache_error: bool,
    retry_at: Option<DateTime<Utc>>,
    rendered: bool,
    last_frame: Option<Instant>,
    published: bool,
}
impl State {
    fn load(&mut self, data: Option<&Path>) -> Result<(), String> {
        if self.snapshot.is_none() {
            let (snapshot, texture, bundled) = restore(data)?;
            self.snapshot = Some(snapshot);
            self.texture = Some(Arc::new(texture));
            self.bundled = bundled;
        }
        Ok(())
    }
    fn remaining(&self, now: DateTime<Utc>) -> i64 {
        if let Some(retry) = self.retry_at {
            return (retry - now).num_milliseconds().max(0);
        }
        if self.bundled {
            return 0;
        }
        self.snapshot
            .as_ref()
            .map(|s| s.remaining(now) * 1000)
            .unwrap_or(0)
    }
    fn should_refresh(&self, live: bool, now: DateTime<Utc>) -> bool {
        self.rendered && live && self.remaining(now) == 0
    }
    fn refresh_with(
        &mut self,
        now: DateTime<Utc>,
        fetch: impl FnOnce() -> Result<(Snapshot, image::RgbImage), String>,
        persist: impl FnOnce(&Snapshot) -> Result<(), String>,
    ) {
        match fetch() {
            Ok((snapshot, texture)) => {
                self.cache_error = persist(&snapshot).is_err();
                self.snapshot = Some(snapshot);
                self.texture = Some(Arc::new(texture));
                self.bundled = false;
                self.error = false;
                self.retry_at = None;
            }
            Err(_) => {
                self.error = true;
                self.retry_at = Some(now + chrono::Duration::seconds(RETRY));
            }
        }
    }
    fn status(&self, now: DateTime<Utc>) -> Status {
        Status {
            published: self.published,
            retrieved_at: self
                .snapshot
                .as_ref()
                .map(|s| s.retrieved_at.clone())
                .unwrap_or_default(),
            bundled: self.bundled,
            error: self.error,
            cache_error: self.cache_error,
            next_refresh_ms: self.remaining(now).max(1),
        }
    }
}
struct Status {
    published: bool,
    retrieved_at: String,
    bundled: bool,
    error: bool,
    cache_error: bool,
    next_refresh_ms: i64,
}
impl Status {
    fn value(self) -> Value {
        Value::record([
            (
                "src",
                Value::from(if self.published {
                    "host:ascii-earth"
                } else {
                    ""
                }),
            ),
            ("retrievedAt", Value::from(self.retrieved_at.as_str())),
            ("bundled", Value::Bool(self.bundled)),
            ("error", Value::Bool(self.error)),
            ("cacheError", Value::Bool(self.cache_error)),
            ("nextRefreshMs", Value::from(self.next_refresh_ms as f64)),
        ])
    }
}
async fn off_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, mut rx) = zgx::task::latest();
    std::thread::spawn(move || {
        tx.send(work());
    });
    rx.recv().await
}
struct Shared {
    state: Mutex<State>,
    busy: AtomicBool,
    fetch_busy: AtomicBool,
    generation: AtomicU64,
}
impl Shared {
    fn begin(this: &Arc<Self>) -> Option<Busy> {
        if this.busy.swap(true, Ordering::AcqRel) {
            None
        } else {
            Some(Busy(this.clone()))
        }
    }
}
struct FetchBusy(Arc<Shared>);
impl Drop for FetchBusy {
    fn drop(&mut self) {
        self.0.fetch_busy.store(false, Ordering::Release);
    }
}
struct Busy(Arc<Shared>);
impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.store(false, Ordering::Release);
    }
}

pub fn install(host: &ScriptHost) {
    install_with_data(host, crate::engine::data_dir());
}

fn install_with_data(host: &ScriptHost, data_dir: Option<PathBuf>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State::default()),
        busy: AtomicBool::new(false),
        fetch_busy: AtomicBool::new(false),
        generation: AtomicU64::new(0),
    });
    let pause = shared.clone();
    host.action("ascii_earth.pause", move |_| {
        pause.generation.fetch_add(1, Ordering::SeqCst);
    });
    let status = shared.clone();
    let status_data = data_dir.clone();
    host.async_action("ascii_earth.status", move |_| {
        let shared = status.clone();
        let data = status_data.clone();
        async move {
            off_thread(move || {
                let mut state = shared.state.lock().map_err(|e| e.to_string())?;
                state.load(data.as_deref())?;
                Ok::<_, String>(state.status(Utc::now()))
            })
            .await
            .ok_or("Earth worker stopped")?
            .map(Status::value)
        }
    });
    let refresh_shared = shared.clone();
    let refresh_data = data_dir.clone();
    host.async_action("ascii_earth.refresh", move |arg| {
        let shared = refresh_shared.clone();
        let data = refresh_data.clone();
        let active = arg.field("active").is_some_and(Value::truthy);
        let live = arg.field("live").is_some_and(Value::truthy);
        let epoch = shared.generation.load(Ordering::SeqCst);
        async move {
            if !active || !live || shared.fetch_busy.swap(true, Ordering::AcqRel) {
                return Ok(Value::Nil);
            }
            let guard = FetchBusy(shared.clone());
            let work_shared = shared.clone();
            let result = off_thread(move || {
                let _guard = guard;
                {
                    let mut state = work_shared.state.lock().map_err(|e| e.to_string())?;
                    state.load(data.as_deref())?;
                    if !state.should_refresh(true, Utc::now())
                        || work_shared.generation.load(Ordering::SeqCst) != epoch
                    {
                        return Ok::<_, String>(Some(state.status(Utc::now())));
                    }
                }
                // Network and disk work do not hold the frame/status mutex.
                let downloaded = download();
                let cache_error = match &downloaded {
                    Ok((snapshot, _)) => data
                        .as_deref()
                        .is_some_and(|dir| save(dir, snapshot).is_err()),
                    Err(_) => false,
                };
                let mut state = work_shared.state.lock().map_err(|e| e.to_string())?;
                state.refresh_with(
                    Utc::now(),
                    || downloaded,
                    |_| {
                        if cache_error {
                            Err("cache write failed".into())
                        } else {
                            Ok(())
                        }
                    },
                );
                Ok(Some(state.status(Utc::now())))
            })
            .await
            .ok_or("Earth worker stopped")??;
            Ok(result.map_or(Value::Nil, Status::value))
        }
    });
    let render_host = host.clone();
    host.async_action("ascii_earth.frame", move |arg| {
        let shared = shared.clone();
        let data = data_dir.clone();
        let host = render_host.clone();
        let phase = arg.field("phase").and_then(Value::as_f64).unwrap_or(0.0) as f32;
        let light = arg.field("light").is_some_and(Value::truthy);
        let active = arg.field("active").is_some_and(Value::truthy);
        let epoch = shared.generation.load(Ordering::SeqCst);
        async move {
            if !active {
                return Ok(Value::Nil);
            }
            let Some(guard) = Shared::begin(&shared) else {
                return Ok(Value::Nil);
            };
            let work_shared = shared.clone();
            let result = off_thread(move || {
                let _busy = guard;
                let mut state = work_shared.state.lock().map_err(|e| e.to_string())?;
                state.load(data.as_deref())?;
                if work_shared.generation.load(Ordering::SeqCst) != epoch {
                    return Err("cancelled".to_string());
                }
                if let Some(last) = state.last_frame {
                    let delay = Duration::from_millis(100).saturating_sub(last.elapsed());
                    if !delay.is_zero() {
                        std::thread::sleep(delay);
                    }
                }
                if work_shared.generation.load(Ordering::SeqCst) != epoch {
                    return Err("cancelled".to_string());
                }
                let pixels = crate::ascii_earth_renderer::render(
                    state.texture.as_ref().ok_or("missing texture")?,
                    phase,
                    light,
                );
                state.last_frame = Some(Instant::now());
                state.rendered = true;
                state.published = true;
                Ok::<_, String>((pixels.into_raw(), state.status(Utc::now())))
            })
            .await
            .ok_or("Earth worker stopped")?;
            let result = match result {
                Ok(result) => result,
                Err(error) if error == "cancelled" => return Ok(Value::Nil),
                Err(error) => return Err(error),
            };
            if shared.generation.load(Ordering::SeqCst) != epoch {
                return Ok(Value::Nil);
            }
            let image = zgx::image::ImageData::new(640, 640, result.0).map_err(str::to_string)?;
            host.image(IMAGE_KEY, Some(Arc::new(image)));
            Ok(result.1.value())
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_host_publishes_a_rendered_image() {
        use zgx_script::testing::TestApp;
        let dir = tempfile::tempdir().unwrap();
        let entry = dir.path().join("earth.luau");
        std::fs::write(&entry, r#"
local status = ui.state("earth_host_test_status", "waiting")
ui.call("ascii_earth.frame", {active = true, live = false, phase = 0, light = false}):after(function(result)
    if result and result.src == "host:ascii-earth" then status:set("ready") else status:set("failed") end
end, function() status:set("failed") end)
return ui.column {
    ui.text { function() return status:get() end },
    ui.image { id = "earth", src = "host:ascii-earth", w = 640, h = 640 },
}
"#).unwrap();
        let data = dir.path().to_path_buf();
        let mut app = TestApp::new(move |runtime| {
            let host = ScriptHost::new(runtime, entry);
            install_with_data(&host, Some(data));
            host
        });
        assert!(
            app.wait_until(|app| app.find("\"ready\"").is_some()),
            "{}",
            app.tree()
        );
        app.ui.prepare_frame();
        let node = app.find("#earth").unwrap();
        let scene = app.ui.scene.borrow();
        let mut stack = vec![node];
        let mut found = false;
        while let Some(node) = stack.pop() {
            if let zgx::scene::NodeKind::Image(image) = scene.kind(node) {
                found = image.width() == 640
                    && image.height() == 640
                    && image.pixels().chunks_exact(4).any(|pixel| pixel[3] != 0);
                break;
            }
            stack.extend(scene.children(node).iter().copied());
        }
        assert!(found, "host image was not published");
        assert_eq!(app.error(), None);
    }

    #[test]
    fn cache_atomic_restore_and_corruption_fallback() {
        let dir = tempfile::tempdir().unwrap();
        let (snapshot, image, bundled) = restore(Some(dir.path())).unwrap();
        assert!(bundled);
        save(dir.path(), &snapshot).unwrap();
        let (_, restored, bundled) = restore(Some(dir.path())).unwrap();
        assert!(!bundled);
        assert_eq!(image, restored);
        assert_eq!(
            std::fs::read_dir(dir.path().join("cache")).unwrap().count(),
            1
        );
        std::fs::write(cache_path(dir.path()), b"broken").unwrap();
        assert!(restore(Some(dir.path())).unwrap().2);
    }
    #[test]
    fn first_frame_offline_failure_retains_texture_and_retries_then_success_waits_three_hours() {
        let now = DateTime::parse_from_rfc3339("2026-11-02T20:28:14Z")
            .unwrap()
            .with_timezone(&Utc);
        let (snapshot, texture, _) = restore(None).unwrap();
        let mut state = State {
            snapshot: Some(snapshot.clone()),
            texture: Some(Arc::new(texture.clone())),
            bundled: true,
            ..State::default()
        };
        assert!(!state.should_refresh(true, now));
        state.rendered = true;
        assert!(!state.should_refresh(false, now));
        assert!(state.should_refresh(true, now));
        state.refresh_with(
            now,
            || Err("offline".into()),
            |_| panic!("must not write on failure"),
        );
        assert!(state.error);
        assert_eq!(state.texture.as_ref().unwrap().as_ref(), &texture);
        assert_eq!(state.snapshot.as_ref().unwrap().image, snapshot.image);
        assert!(!state.should_refresh(true, now + chrono::Duration::seconds(RETRY - 1)));
        let retry = now + chrono::Duration::seconds(RETRY);
        assert!(state.should_refresh(true, retry));
        let mut fresh = snapshot.clone();
        fresh.retrieved_at = retry.to_rfc3339();
        let mut saved = false;
        state.refresh_with(
            retry,
            || Ok((fresh, texture)),
            |_| {
                saved = true;
                Ok(())
            },
        );
        assert!(saved);
        assert!(!state.error);
        assert!(!state.should_refresh(true, retry + chrono::Duration::seconds(REFRESH - 1)));
        assert!(state.should_refresh(true, retry + chrono::Duration::seconds(REFRESH)));
    }

    #[test]
    fn worker_gate_and_generation_bound_and_cancel_requests() {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            busy: AtomicBool::new(false),
            fetch_busy: AtomicBool::new(false),
            generation: AtomicU64::new(0),
        });
        let epoch = shared.generation.load(Ordering::SeqCst);
        let first = Shared::begin(&shared).unwrap();
        assert!(Shared::begin(&shared).is_none());
        shared.generation.fetch_add(1, Ordering::SeqCst);
        assert_ne!(epoch, shared.generation.load(Ordering::SeqCst));
        drop(first);
        assert!(Shared::begin(&shared).is_some());
    }

    #[test]
    fn staleness_and_retry_use_injected_clock() {
        let now = DateTime::parse_from_rfc3339("2026-11-02T20:28:14Z")
            .unwrap()
            .with_timezone(&Utc);
        let (snapshot, _, _) = restore(None).unwrap();
        assert_eq!(snapshot.remaining(now), REFRESH);
        assert_eq!(snapshot.remaining(now + chrono::Duration::hours(2)), 3600);
        assert_eq!(snapshot.remaining(now + chrono::Duration::hours(3)), 0);
        let state = State {
            snapshot: Some(snapshot),
            retry_at: Some(now + chrono::Duration::seconds(RETRY)),
            ..State::default()
        };
        assert_eq!(state.remaining(now), RETRY * 1000);
        assert_eq!(state.remaining(now + chrono::Duration::seconds(RETRY)), 0);
    }
}
