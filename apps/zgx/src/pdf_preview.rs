//! Files-page PDF sessions and a bounded PNG cache. Every blocking operation
//! (including dropping a renderer) runs outside the script/window thread.
use std::{
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    task::Poll,
    time::Duration,
};
use zgx_script::{ScriptHost, Value};
#[cfg(test)]
mod reload_tests;
mod sessions;
pub(crate) use sessions::{Guard as OpenGuard, Owner};

const PIXEL_BYTES: usize = 64 * 1024 * 1024;
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(180);
static NEXT: AtomicU64 = AtomicU64::new(1);
// A burst of requests from several panes must not make active children evict
// each other while they are still parsing or rasterizing.
static ACTIVE: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
struct Permit;
impl Permit {
    fn acquire() -> Self {
        Self::acquire_while(|| true).expect("an unconditional permit")
    }
    /// Waits for a slot only while `wanted` holds, so a page scrolled away or a
    /// closed preview stops waiting (and lets its document go) promptly.
    fn acquire_while(wanted: impl Fn() -> bool) -> Option<Self> {
        let mut active = ACTIVE.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if !wanted() {
                return None;
            }
            if *active < 2 {
                *active += 1;
                return Some(Self);
            }
            active = ACTIVE
                .1
                .wait_timeout(active, Duration::from_millis(50))
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}
impl Drop for Permit {
    fn drop(&mut self) {
        *ACTIVE.0.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        ACTIVE.1.notify_one();
    }
}

struct Document {
    worker: crate::pdf::Worker,
    pages: Vec<f64>,
    dir: Arc<CacheDir>,
}
struct CacheDir {
    path: PathBuf,
    lease: Option<std::fs::File>,
}
impl CacheDir {
    fn open(root: PathBuf) -> Result<Self, String> {
        let base = root.join("pdf-preview-cache");
        let path = base.join(format!("process-{}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        let lease = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path.join("lease"))
            .map_err(|e| e.to_string())?;
        lease
            .try_lock()
            .map_err(|e| format!("The PDF cache is busy: {e}"))?;
        // Reclaim abandoned directories after a crash, without touching a
        // directory leased by another running desktop process.
        if let Ok(entries) = std::fs::read_dir(&base) {
            for entry in entries.flatten() {
                if entry.path() == path
                    || !entry.file_type().is_ok_and(|t| t.is_dir())
                    || !entry.file_name().to_string_lossy().starts_with("process-")
                {
                    continue;
                }
                let Ok(old) = std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(entry.path().join("lease"))
                else {
                    continue;
                };
                if old.try_lock().is_ok() {
                    // Keep the lease while removing pages; close it before
                    // removing the directory for Windows file semantics.
                    if let Ok(files) = std::fs::read_dir(entry.path()) {
                        for file in files.flatten() {
                            if file.path().extension().is_some_and(|e| e == "png") {
                                let _ = std::fs::remove_file(file.path());
                            }
                        }
                    }
                    drop(old);
                    let _ = std::fs::remove_file(entry.path().join("lease"));
                    let _ = std::fs::remove_dir(entry.path());
                }
            }
        }
        if let Ok(files) = std::fs::read_dir(&path) {
            for file in files.flatten() {
                if file.path().extension().is_some_and(|e| e == "png") {
                    let _ = std::fs::remove_file(file.path());
                }
            }
        }
        Ok(Self {
            path,
            lease: Some(lease),
        })
    }
}
impl Drop for CacheDir {
    fn drop(&mut self) {
        self.lease.take();
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
struct Cached {
    key: String,
    file: PathBuf,
    cost: usize,
}
#[derive(Default)]
struct Store {
    documents: HashMap<String, Arc<Document>>,
    images: VecDeque<Cached>,
    cost: usize,
    // Keep each process lease until exit so closing one document cannot race
    // another document opening the same cache directory.
    dirs: HashMap<PathBuf, Arc<CacheDir>>,
}
fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(Default::default)
}
/// Render requests still wanted by their page, as `<document>#<request>`.
/// Its own short-held lock: the script thread marks and cancels requests here
/// and must never wait on the store, which workers hold during disk I/O.
fn pending() -> &'static Mutex<HashSet<String>> {
    static PENDING: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

pub async fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    let (tx, mut rx) = zgx::task::latest();
    std::thread::spawn(move || tx.send(work()));
    rx.recv()
        .await
        .ok_or_else(|| "The PDF renderer stopped unexpectedly.".into())
}

pub async fn transfer<T>(future: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    deadline(future, TRANSFER_TIMEOUT).await
}

async fn deadline<T>(
    future: impl Future<Output = Result<T, String>>,
    within: Duration,
) -> Result<T, String> {
    let mut future = std::pin::pin!(future);
    let mut timer = std::pin::pin!(zgx::timer::sleep(within));
    std::future::poll_fn(move |cx| {
        if timer.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(
                "The PDF transfer timed out. Try opening it again.".into()
            ));
        }
        future.as_mut().poll(cx)
    })
    .await
}

pub fn install(cx: &mut zgx_desktop::WindowContext, host: &ScriptHost) -> Arc<Owner> {
    let owner = Owner::new(|ids| {
        if !ids.is_empty() {
            std::thread::spawn(move || {
                for id in ids {
                    close(&id);
                }
            });
        }
    });
    let scale = host.shared("files.pdf_scale", Value::Num(1.0));
    let displays = cx.window_info.displays.clone();
    let current = cx.window_info.current_display.clone();
    let effect = std::cell::RefCell::new(Some(cx.ui.runtime.effect(move || {
        let index = current.get();
        let value = displays.with(|items| {
            index
                .and_then(|i| items.get(i))
                .map_or(1.0, |d| d.scale_factor)
        });
        scale.set(Value::Num(value));
    })));
    let closed = owner.clone();
    cx.on_closed(move || {
        effect.borrow_mut().take();
        closed.reset();
    });
    host.async_action("files.pdf_render", |arg| {
        // Mark the request wanted before this call returns to the script, so a
        // cancel the page sends at any later moment is never lost to a race.
        let id = arg.field("id").map(crate::auth::text).unwrap_or_default();
        let pending = Pending::mark(&id, arg.field("request").map(crate::auth::text));
        async move {
        let number = |key| match arg.field(key) {
            Some(Value::Num(n)) => *n,
            _ => 0.0,
        };
        let page = number("page");
        let width = number("width");
        let scale = number("scale");
        if !page.is_finite()
            || page < 0.0
            || page.fract() != 0.0
            || !width.is_finite()
            || width <= 0.0
            || !scale.is_finite()
            || scale <= 0.0
        {
            return Err("Invalid PDF page dimensions.".into());
        }
        let file = off_thread(move || render(&id, page as usize, width, scale, pending)).await??;
        Ok(Value::record([(
            "src",
            Value::from(file.to_string_lossy().as_ref()),
        )]))
        }
    });
    let reset = owner.clone();
    host.function("files.pdf_release_all", move |_| {
        Value::Num(reset.reset() as f64)
    });
    let release = owner.clone();
    host.function("files.pdf_release", move |arg| {
        if let Some(Value::Num(generation)) = arg.field("generation") {
            release.release(
                *generation as u64,
                &arg.field("view").map(crate::auth::text).unwrap_or_default(),
            );
        }
        Value::Nil
    });
    host.action("files.pdf_cancel", |arg| {
        let id = arg.field("id").map(crate::auth::text).unwrap_or_default();
        let request = arg.field("request").map(crate::auth::text).unwrap_or_default();
        cancel(&id, &request);
    });
    let close = owner.clone();
    host.action("files.pdf_close", move |arg| {
        let id = crate::auth::text(&arg);
        close.close_id(&id);
    });
    owner
}

pub fn open(bytes: Vec<u8>, data_dir: PathBuf) -> Result<(String, Vec<f64>), String> {
    let (worker, pages) = {
        let _permit = Permit::acquire();
        crate::pdf::Worker::open(bytes)?
    };
    let id = NEXT.fetch_add(1, Ordering::Relaxed).to_string();
    let mut state = store().lock().unwrap_or_else(|e| e.into_inner());
    let dir = match state.dirs.get(&data_dir).cloned() {
        Some(dir) => dir,
        None => {
            let dir = Arc::new(CacheDir::open(data_dir.clone())?);
            state.dirs.insert(data_dir, dir.clone());
            dir
        }
    };
    let document = Arc::new(Document {
        worker,
        pages: pages.clone(),
        dir,
    });
    state.documents.insert(id.clone(), document);
    Ok((id, pages))
}

fn dimensions(ratio: f64, width: f64, scale: f64) -> Result<(u32, u32), String> {
    if !ratio.is_finite()
        || ratio <= 0.0
        || !width.is_finite()
        || !scale.is_finite()
        || width <= 0.0
        || scale <= 0.0
    {
        return Err("Invalid PDF page dimensions.".into());
    }
    let w = (width * scale)
        .min(4096.0)
        .min(4096.0 / ratio)
        .min((8_388_608.0 / ratio).sqrt())
        .floor()
        .max(1.0) as u32;
    let h = ((w as f64 * ratio).round().clamp(1.0, 4096.0) as u32).min(8_388_608 / w);
    Ok((w, h))
}

const CANCELLED: &str = "The PDF page is no longer shown.";

fn cancel(id: &str, request: &str) {
    pending().lock().unwrap_or_else(|e| e.into_inner()).remove(&format!("{id}#{request}"));
}

/// A render request's "still wanted" mark, forgotten however the render ends.
struct Pending(Option<String>);
impl Pending {
    fn mark(id: &str, request: Option<String>) -> Self {
        let key = request.filter(|r| !r.is_empty()).map(|r| format!("{id}#{r}"));
        if let Some(key) = &key {
            pending().lock().unwrap_or_else(|e| e.into_inner()).insert(key.clone());
        }
        Self(key)
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(key) = self.0.take() {
            pending().lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
        }
    }
}

fn render(id: &str, page: usize, width: f64, scale: f64, pending: Pending) -> Result<PathBuf, String> {
    let document = {
        let state = store().lock().unwrap_or_else(|e| e.into_inner());
        state
            .documents
            .get(id)
            .cloned()
            .ok_or("The PDF is no longer open. Open it again.")?
    };
    let wanted = || {
        // Never hold both locks at once.
        let still_asked = match &pending.0 {
            Some(key) => self::pending().lock().unwrap_or_else(|e| e.into_inner()).contains(key),
            None => true,
        };
        still_asked
            && store().lock().unwrap_or_else(|e| e.into_inner()).documents.get(id).is_some_and(|open| Arc::ptr_eq(open, &document))
    };
    let pair = document
        .pages
        .get(page..page.saturating_add(2))
        .filter(|p| p.len() == 2)
        .ok_or("This PDF page isn't available.")?;
    let (w, h) = dimensions(pair[1] - pair[0], width, scale)?;
    let key = format!("{id}-{page}-{w}-{h}");
    {
        let mut state = store().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = state.images.iter().position(|e| e.key == key) {
            let cached = state.images.remove(i).unwrap();
            let file = cached.file.clone();
            state.images.push_back(cached);
            return Ok(file);
        }
    }
    let rgba = {
        let Some(_permit) = Permit::acquire_while(&wanted) else {
            return Err(CANCELLED.into());
        };
        document.worker.render(page, w, h)?
    };
    let file = document.dir.path.join(format!("{key}.png"));
    let mut encoded = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut encoded, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(&rgba))
            .map_err(|e| format!("The PDF page couldn't be kept: {e}"))?;
    }
    // Charge for both the decoded page and its atlas copy, as the old viewer
    // did, and also bound the actual PNG bytes kept on disk.
    let cost = (rgba.len() * 2).max(encoded.len());
    if cost > PIXEL_BYTES {
        return Err("This PDF is too large or complex to preview.".into());
    }
    let mut state = store().lock().unwrap_or_else(|e| e.into_inner());
    if !state.documents.contains_key(id) {
        return Err("The PDF was closed.".into());
    }
    if state.images.iter().any(|e| e.key == key) {
        return Ok(file);
    }
    while state.cost + cost > PIXEL_BYTES {
        evict_image(&mut state);
    }
    std::fs::write(&file, encoded).map_err(|e| format!("The PDF page couldn't be kept: {e}"))?;
    state.cost += cost;
    state.images.push_back(Cached {
        key,
        file: file.clone(),
        cost,
    });
    Ok(file)
}

fn evict_image(state: &mut Store) {
    if let Some(old) = state.images.pop_front() {
        state.cost -= old.cost;
        let _ = std::fs::remove_file(old.file);
    }
}
fn remove(state: &mut Store, id: &str) {
    state.documents.remove(id);
    let prefix = format!("{id}-");
    let mut i = 0;
    while i < state.images.len() {
        if state.images[i].key.starts_with(&prefix) {
            let old = state.images.remove(i).unwrap();
            state.cost -= old.cost;
            let _ = std::fs::remove_file(old.file);
        } else {
            i += 1;
        }
    }
}
fn close(id: &str) {
    remove(&mut store().lock().unwrap_or_else(|e| e.into_inner()), id);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_page_no_longer_wanted_stops_waiting_for_a_render_slot() {
        let held = [Permit::acquire(), Permit::acquire()];
        let wanted = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let flag = wanted.clone();
        let waiter = std::thread::spawn(move || Permit::acquire_while(|| flag.load(Ordering::SeqCst)).is_some());
        std::thread::sleep(Duration::from_millis(120));
        wanted.store(false, Ordering::SeqCst);
        assert!(!waiter.join().unwrap(), "a cancelled request gives up its place");
        drop(held);
        assert!(Permit::acquire_while(|| true).is_some());
    }
    #[test]
    fn a_cancelled_request_is_forgotten_and_never_leaks() {
        {
            let _pending = Pending::mark("doc", Some("7".into()));
            assert!(pending().lock().unwrap().contains("doc#7"), "marked as the call is made");
            cancel("doc", "7");
            assert!(!pending().lock().unwrap().contains("doc#7"));
            pending().lock().unwrap().insert("doc#7".into());
        }
        assert!(!pending().lock().unwrap().contains("doc#7"), "the mark goes when the render ends");
        // Marking and cancelling never wait on the store a worker may hold.
        let held = store().lock().unwrap();
        let marked = std::thread::spawn(|| {
            let mark = Pending::mark("other", Some("1".into()));
            cancel("other", "1");
            drop(mark);
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(marked.is_finished(), "marking waited on the store lock");
        drop(held);
        marked.join().unwrap();
        assert!(Pending::mark("doc", None).0.is_none() && Pending::mark("doc", Some(String::new())).0.is_none());
    }
    #[test]
    fn page_dimensions_fit_limits_and_scale() {
        assert_eq!(dimensions(2.0, 300.0, 2.0).unwrap(), (600, 1200));
        for ratio in [0.01, 1.0, 2.0, 100.0] {
            let (w, h) = dimensions(ratio, 10000.0, 4.0).unwrap();
            assert!(w <= 4096 && h <= 4096 && u64::from(w) * u64::from(h) <= 8_388_608);
        }
        assert!(dimensions(f64::NAN, 1.0, 1.0).is_err());
    }
    #[test]
    fn cached_pixels_are_released_on_eviction_and_close() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("page.png");
        std::fs::write(&file, b"png").unwrap();
        let mut state = Store::default();
        state.images.push_back(Cached {
            key: "1-0".into(),
            file: file.clone(),
            cost: 1024,
        });
        state.cost = 1024;
        let recent = dir.path().join("recent.png");
        std::fs::write(&recent, b"png").unwrap();
        state.images.push_back(Cached {
            key: "2-0".into(),
            file: recent.clone(),
            cost: 2048,
        });
        state.cost += 2048;
        evict_image(&mut state);
        assert_eq!(state.cost, 2048);
        assert!(!file.exists());
        assert!(recent.exists());
        remove(&mut state, "2");
        remove(&mut state, "1");
        assert_eq!(state.cost, 0);
        assert!(!recent.exists());
        assert!(state.images.is_empty());
    }

    #[test]
    fn cache_reclaims_abandoned_files_and_preserves_leased_directories() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().join("pdf-preview-cache");
        let stale = base.join("process-stale");
        let active = base.join("process-active");
        for dir in [&stale, &active] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("page.png"), b"png").unwrap();
            std::fs::write(dir.join("lease"), []).unwrap();
        }
        let lease = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(active.join("lease"))
            .unwrap();
        lease.try_lock().unwrap();
        let cache = CacheDir::open(root.path().to_owned()).unwrap();
        assert!(!stale.exists());
        assert!(active.join("page.png").exists());
        let path = cache.path.clone();
        drop(cache);
        assert!(!path.exists());
    }

    #[test]
    fn transfer_deadline_cancels_a_stalled_read() {
        let mut read = Box::pin(deadline(
            std::future::pending::<Result<(), String>>(),
            Duration::from_millis(5),
        ));
        let waker = std::task::Waker::noop();
        let mut cx = std::task::Context::from_waker(waker);
        let until = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            if let Poll::Ready(result) = read.as_mut().poll(&mut cx) {
                assert!(result.unwrap_err().contains("timed out"));
                break;
            }
            assert!(std::time::Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
