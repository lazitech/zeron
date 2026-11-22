//! A small, throttled native globe. Network refreshes never drive animation.
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use base64::Engine as _;
use futures::AsyncReadExt as _;
use gpui::{App, Global, RenderImage};
use serde::{Deserialize, Serialize};

const URL: &str = "https://clouds.matteason.co.uk/images/1024x512/earth.jpg";
const REFRESH: Duration = Duration::from_secs(3 * 60 * 60);
const RETRY: Duration = Duration::from_secs(15 * 60);
const MAX_IMAGE_BYTES: usize = 1024 * 1024;
const MAX_CACHE_BYTES: u64 = 2 * 1024 * 1024;
const CACHE_FILE: &str = "ascii-earth.json";
type FrameKey = (u16, bool, u64);

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    retrieved_at: String,
    last_modified: Option<String>,
    /// One atomic file keeps the image and its timestamps together.
    image: String,
}

impl Snapshot {
    fn decode(&self) -> Result<image::RgbImage> {
        ensure!(
            self.image.len() <= MAX_IMAGE_BYTES * 4 / 3 + 4,
            "Earth cache is too large"
        );
        chrono::DateTime::parse_from_rfc3339(&self.retrieved_at)?;
        let bytes = base64::engine::general_purpose::STANDARD.decode(&self.image)?;
        crate::ascii_earth_renderer::decode_texture(&bytes)
    }

    fn remaining(&self) -> Duration {
        let age = chrono::DateTime::parse_from_rfc3339(&self.retrieved_at)
            .ok()
            .and_then(|at| {
                (chrono::Utc::now() - at.with_timezone(&chrono::Utc))
                    .to_std()
                    .ok()
            })
            .unwrap_or(REFRESH);
        REFRESH.saturating_sub(age)
    }
}

struct EarthState {
    restored: bool,
    restoring: bool,
    fetching: bool,
    next_refresh: Instant,
    texture: Option<Arc<image::RgbImage>>,
    snapshot: Option<Snapshot>,
    bundled: bool,
    error: Option<String>,
    cache_error: Option<String>,
    generation: u64,
    image: Option<Arc<RenderImage>>,
    retired: Vec<Arc<RenderImage>>,
    awaiting_paint: bool,
    owner: Option<gpui::EntityId>,
    shown: Option<FrameKey>,
    wanted: Option<FrameKey>,
    rendering: bool,
}

impl Default for EarthState {
    fn default() -> Self {
        Self {
            restored: false,
            restoring: false,
            fetching: false,
            next_refresh: Instant::now(),
            texture: None,
            snapshot: None,
            bundled: true,
            error: None,
            cache_error: None,
            generation: 0,
            image: None,
            retired: Vec::new(),
            awaiting_paint: false,
            owner: None,
            shown: None,
            wanted: None,
            rendering: false,
        }
    }
}
impl Global for EarthState {}

fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join(CACHE_FILE)
}

fn restore(data_dir: &Path) -> Result<(Snapshot, image::RgbImage, bool)> {
    let path = cache_path(data_dir);
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() <= MAX_CACHE_BYTES)
        && let Ok(bytes) = std::fs::read(&path)
        && let Ok(snapshot) = serde_json::from_slice::<Snapshot>(&bytes)
        && let Ok(texture) = snapshot.decode()
    {
        return Ok((snapshot, texture, false));
    }
    let metadata: serde_json::Value =
        serde_json::from_str(include_str!("../assets/earth/snapshot.json"))?;
    let bytes = include_bytes!("../assets/earth/earth.jpg");
    let snapshot = Snapshot {
        retrieved_at: metadata["retrievedAt"]
            .as_str()
            .context("Earth snapshot timestamp")?
            .into(),
        last_modified: metadata["lastModified"].as_str().map(str::to_owned),
        image: base64::engine::general_purpose::STANDARD.encode(bytes),
    };
    let texture = snapshot.decode()?;
    Ok((snapshot, texture, true))
}

fn save(data_dir: &Path, snapshot: &Snapshot) -> Result<()> {
    let path = cache_path(data_dir);
    std::fs::create_dir_all(path.parent().context("Earth cache directory")?)?;
    let temporary = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        std::fs::write(&temporary, serde_json::to_vec(snapshot)?)?;
        std::fs::rename(&temporary, &path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result
}

/// Still/reduced-motion globes also check for new data. This wakes the UI once;
/// the visible homepage decides whether a request is needed, so hidden pages
/// neither animate nor poll the network.
fn wake_after(delay: Duration, cx: &mut App) {
    if delay.is_zero() {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|cx| cx.refresh_windows())
    })
    .detach();
}

fn start_restore(data_dir: PathBuf, cx: &mut App) {
    cx.global_mut::<EarthState>().restoring = true;
    let work = cx
        .background_executor()
        .spawn(async move { restore(&data_dir) });
    cx.spawn(async move |cx| {
        let result = work.await;
        cx.update(|cx| {
            let state = cx.global_mut::<EarthState>();
            state.restoring = false;
            state.restored = true;
            match result {
                Ok((snapshot, texture, bundled)) => {
                    state.next_refresh = Instant::now()
                        + if bundled {
                            Duration::ZERO
                        } else {
                            snapshot.remaining()
                        };
                    state.texture = Some(Arc::new(texture));
                    state.snapshot = Some(snapshot);
                    state.bundled = bundled;
                    state.generation += 1;
                }
                Err(error) => {
                    state.error = Some(error.to_string());
                }
            }
            let delay = state.next_refresh.saturating_duration_since(Instant::now());
            wake_after(delay, cx);
            cx.refresh_windows();
        })
    })
    .detach();
}

fn start_refresh(data_dir: PathBuf, cx: &mut App) {
    cx.global_mut::<EarthState>().fetching = true;
    let client = cx.http_client();
    cx.spawn(async move |cx| {
        let downloaded: Result<Snapshot> = async {
            let mut response = client.get(URL, ().into(), true).await?;
            ensure!(
                response.status().is_success(),
                "Cloud map returned {}",
                response.status()
            );
            let last_modified = response
                .headers()
                .get("last-modified")
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned);
            let mut bytes = Vec::new();
            response
                .body_mut()
                .take(MAX_IMAGE_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
                .await?;
            ensure!(bytes.len() <= MAX_IMAGE_BYTES, "Cloud map is too large");
            Ok(Snapshot {
                retrieved_at: chrono::Utc::now().to_rfc3339(),
                last_modified,
                image: base64::engine::general_purpose::STANDARD.encode(bytes),
            })
        }
        .await;
        let work = cx.background_executor().spawn(async move {
            let snapshot = downloaded?;
            let texture = snapshot.decode()?;
            // A read-only cache must not prevent a valid live image from displaying.
            let cache_error = save(&data_dir, &snapshot)
                .err()
                .map(|error| error.to_string());
            Ok::<_, anyhow::Error>((snapshot, texture, cache_error))
        });
        let result = work.await;
        cx.update(|cx| {
            let state = cx.global_mut::<EarthState>();
            state.fetching = false;
            match result {
                Ok((snapshot, texture, cache_error)) => {
                    state.texture = Some(Arc::new(texture));
                    state.snapshot = Some(snapshot);
                    state.bundled = false;
                    state.error = None;
                    state.cache_error = cache_error;
                    state.generation += 1;
                    state.next_refresh = Instant::now() + REFRESH;
                }
                Err(error) => {
                    tracing::debug!(%error, "ASCII Earth keeps its last valid cloud map");
                    state.error = Some(error.to_string());
                    state.next_refresh = Instant::now() + RETRY;
                }
            }
            let delay = state.next_refresh.saturating_duration_since(Instant::now());
            wake_after(delay, cx);
            cx.refresh_windows();
        })
    })
    .detach();
}

/// Called only while the globe is visible. At most one raster job is in flight.
pub(crate) fn frame(
    phase: f32,
    light: bool,
    data_dir: &Path,
    live: bool,
    owner: Option<gpui::EntityId>,
    cx: &mut App,
) -> Option<Arc<RenderImage>> {
    let state = cx.default_global::<EarthState>();
    let restore = !state.restored && !state.restoring;
    // Wall-clock age also catches a laptop waking after a long suspend.
    let stale_after_sleep = !state.bundled
        && state.error.is_none()
        && state
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.remaining().is_zero());
    let refresh = state.restored
        && live
        && !state.fetching
        && (Instant::now() >= state.next_refresh || stale_after_sleep);
    if restore {
        start_restore(data_dir.to_path_buf(), cx);
    }
    if refresh {
        start_refresh(data_dir.to_path_buf(), cx);
    }
    let phase = if phase.is_finite() {
        phase.rem_euclid(1.0)
    } else {
        0.0
    };
    // A 120-second turn at ten raster frames per second; other UI refreshes
    // cannot turn completion notifications into an unbounded rendering loop.
    let state = cx.global_mut::<EarthState>();
    state.owner = owner;
    let key = ((phase * 1200.0) as u16, light, state.generation);
    state.wanted = Some(key);
    let work = if state.shown != Some(key) && !state.rendering && !state.awaiting_paint {
        state.texture.clone().map(|texture| {
            state.rendering = true;
            texture
        })
    } else {
        None
    };
    let image = state.image.clone();
    if let Some(texture) = work {
        let work = cx.background_executor().spawn(async move {
            let mut pixels =
                crate::ascii_earth_renderer::render(&texture, f32::from(key.0) / 1200.0, light);
            // GPUI's image contract is BGRA; the pure renderer returns RGBA.
            for pixel in pixels.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            Arc::new(RenderImage::new([image::Frame::new(pixels)]))
        });
        cx.spawn(async move |cx| {
            let image = work.await;
            cx.update(|cx| {
                let reduced = cx.reduce_motion();
                let state = cx.global_mut::<EarthState>();
                let notify = state.image.is_none() || reduced;
                state.rendering = false;
                if state
                    .wanted
                    .is_some_and(|wanted| wanted.1 == key.1 && wanted.2 == key.2)
                {
                    state.shown = Some(key);
                    state.awaiting_paint = true;
                    if let Some(old) = state.image.replace(image) {
                        // The current GPUI scene still refers to this atlas
                        // tile until a new frame has actually been painted.
                        state.retired.push(old);
                    }
                }
                let owner = state.owner;
                // During playback the shared clock presents the next image.
                // First/still frames need one notification of their own.
                if notify && let Some(owner) = owner {
                    cx.notify(owner);
                }
            })
        })
        .detach();
    }
    image
}

/// A frame is acknowledged by the canvas, not by its asynchronous producer.
/// Holding at most one unpainted frame also bounds memory for hidden windows.
pub(crate) fn painted(image: &Arc<RenderImage>, cx: &mut App) {
    let reduced = cx.reduce_motion();
    let state = cx.global_mut::<EarthState>();
    if state
        .image
        .as_ref()
        .is_none_or(|shown| shown.id != image.id)
    {
        return;
    }
    state.awaiting_paint = false;
    let notify = if reduced && state.shown != state.wanted {
        state.owner
    } else {
        None
    };
    let retired = std::mem::take(&mut state.retired);
    if !retired.is_empty() {
        cx.defer(move |cx| {
            for old in retired {
                cx.drop_image(old, None);
            }
        });
    }
    if let Some(owner) = notify {
        cx.notify(owner);
    }
}

pub(crate) fn retire(cx: &mut App) {
    if !cx.has_global::<EarthState>() {
        return;
    }
    let state = cx.global_mut::<EarthState>();
    state.wanted = None;
    state.shown = None;
    state.awaiting_paint = false;
    let mut retired = std::mem::take(&mut state.retired);
    retired.extend(state.image.take());
    if !retired.is_empty() {
        cx.defer(move |cx| {
            for old in retired {
                cx.drop_image(old, None);
            }
        });
    }
}

pub(crate) fn source_label(cx: &App) -> String {
    let Some(state) = cx.try_global::<EarthState>() else {
        return "Bundled satellite snapshot; opens instantly offline.".into();
    };
    let Some(snapshot) = &state.snapshot else {
        return "Loading satellite map…".into();
    };
    let time = chrono::DateTime::parse_from_rfc3339(&snapshot.retrieved_at)
        .map(|at| {
            at.with_timezone(&chrono::Utc)
                .format("%Y-%m-%d %H:%M UTC")
                .to_string()
        })
        .unwrap_or_else(|_| "unknown time".into());
    let prefix = if state.bundled {
        "Bundled snapshot retrieved"
    } else {
        "Cloud map retrieved"
    };
    let suffix = if state.fetching {
        " · Updating…"
    } else if state.error.is_some() {
        " · Update unavailable; keeping this image"
    } else if state.cache_error.is_some() {
        " · Live image available; offline cache could not be saved"
    } else {
        ""
    };
    format!("{prefix} {time}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_falls_back_after_corruption_and_writes_atomically() {
        let data = tempfile::tempdir().unwrap();
        let (snapshot, texture, bundled) = restore(data.path()).unwrap();
        assert!(bundled);
        save(data.path(), &snapshot).unwrap();
        let (_, cached, bundled) = restore(data.path()).unwrap();
        assert!(!bundled);
        assert_eq!(cached, texture);
        std::fs::write(cache_path(data.path()), b"broken").unwrap();
        assert!(restore(data.path()).unwrap().2);
    }

    #[test]
    fn cloud_refresh_uses_age_of_cached_image() {
        let mut snapshot = restore(tempfile::tempdir().unwrap().path()).unwrap().0;
        snapshot.retrieved_at = (chrono::Utc::now() - chrono::Duration::hours(4)).to_rfc3339();
        assert_eq!(snapshot.remaining(), Duration::ZERO);
        snapshot.retrieved_at = chrono::Utc::now().to_rfc3339();
        assert!(snapshot.remaining() > REFRESH - Duration::from_secs(1));
        snapshot.retrieved_at = "invalid".into();
        assert!(snapshot.decode().is_err());
    }

    #[gpui::test]
    fn offline_mode_skips_network_and_live_updates_are_cached(cx: &mut gpui::TestAppContext) {
        use gpui::http_client::{FakeHttpClient, Response};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let client = FakeHttpClient::create(move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
            async {
                Ok(Response::builder()
                    .status(200)
                    .body(include_bytes!("../assets/earth/earth.jpg").to_vec().into())
                    .unwrap())
            }
        });
        let data = tempfile::tempdir().unwrap();
        cx.update(|cx| {
            cx.set_http_client(client);
            frame(0.0, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            frame(0.0, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        cx.update(|cx| {
            assert!(cx.global::<EarthState>().image.is_some());
            frame(0.0, false, data.path(), true, None, cx);
        });
        cx.run_until_parked();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        cx.update(|cx| {
            assert!(!cx.global::<EarthState>().bundled);
            frame(0.1, false, data.path(), true, None, cx);
        });
        cx.run_until_parked();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(!restore(data.path()).unwrap().2);
        cx.update(|cx| {
            retire(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(cx.global::<EarthState>().image.is_none());
        });
    }

    #[gpui::test]
    fn failed_cloud_request_preserves_the_last_valid_image(cx: &mut gpui::TestAppContext) {
        use gpui::http_client::{FakeHttpClient, Response};
        let client = FakeHttpClient::create(|_| async {
            Ok(Response::builder()
                .status(503)
                .body(Default::default())
                .unwrap())
        });
        let data = tempfile::tempdir().unwrap();
        cx.update(|cx| {
            cx.set_http_client(client);
            frame(0.0, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            frame(0.0, false, data.path(), true, None, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let state = cx.global::<EarthState>();
            assert!(state.image.is_some());
            assert!(state.texture.is_some());
            assert!(state.error.is_some());
            assert!(state.next_refresh > Instant::now());
            assert!(source_label(cx).contains("keeping this image"));
        });
    }

    #[gpui::test]
    fn leaving_home_discards_an_in_flight_raster(cx: &mut gpui::TestAppContext) {
        let data = tempfile::tempdir().unwrap();
        cx.update(|cx| {
            frame(0.0, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            frame(0.0, false, data.path(), false, None, cx);
            assert!(cx.global::<EarthState>().rendering);
            retire(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let state = cx.global::<EarthState>();
            assert!(!state.rendering);
            assert!(state.image.is_none());
            assert!(state.wanted.is_none());
        });
    }

    #[gpui::test]
    fn a_slow_painter_keeps_its_frame_alive_and_bounds_queued_images(
        cx: &mut gpui::TestAppContext,
    ) {
        let data = tempfile::tempdir().unwrap();
        cx.update(|cx| {
            frame(0.0, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            frame(0.0, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        let first = cx.update(|cx| cx.global::<EarthState>().image.clone().unwrap());
        cx.update(|cx| {
            frame(0.1, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(
                cx.global::<EarthState>().image.as_ref().unwrap().id,
                first.id
            );
            painted(&first, cx);
            frame(0.1, false, data.path(), false, None, cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let second = cx.global::<EarthState>().image.clone().unwrap();
            assert_ne!(second.id, first.id);
            assert_eq!(cx.global::<EarthState>().retired.len(), 1);
            frame(0.2, false, data.path(), false, None, cx);
            assert!(!cx.global::<EarthState>().rendering);
            painted(&second, cx);
            assert!(cx.global::<EarthState>().retired.is_empty());
        });
    }
}
