//! Device-local wallpaper library. All filesystem and image work runs on workers.
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::json;
use zgx_script::{ScriptHost, Value};

pub(crate) const IMPORT_MAX_BYTES: u64 = 24 * 1024 * 1024;
// Preserve the previous decoder's source allocation ceiling for existing files.
pub(crate) const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_MANIFEST: u64 = 256 * 1024;
const MAX_ENTRIES: usize = 48;
const MAX_DIMENSION: u32 = 16_384;
const MAX_PIXELS: u64 = 128 * 1024 * 1024;
const PREVIEW: u32 = 400;

#[derive(Default, Deserialize)]
struct Manifest {
    version: Option<u32>,
    #[serde(default)]
    wallpapers: Vec<ManifestEntry>,
}
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestEntry {
    file: String,
    title: Option<String>,
    credit: Option<String>,
    source_url: Option<String>,
}

fn manifest(folder: &Path) -> HashMap<String, (usize, ManifestEntry)> {
    let mut bytes = Vec::new();
    let Ok(file) = std::fs::File::open(folder.join("wallpapers.json")) else {
        return HashMap::new();
    };
    if file.take(MAX_MANIFEST + 1).read_to_end(&mut bytes).is_err()
        || bytes.len() as u64 > MAX_MANIFEST
    {
        return HashMap::new();
    }
    let Ok(manifest) = serde_json::from_slice::<Manifest>(&bytes) else {
        return HashMap::new();
    };
    if manifest.version != Some(1) {
        return HashMap::new();
    }
    let mut out = HashMap::new();
    for (index, entry) in manifest.wallpapers.into_iter().enumerate() {
        let mut parts = Path::new(&entry.file).components();
        if matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none() {
            out.entry(entry.file.clone()).or_insert((index, entry));
        }
    }
    out
}

fn supported(path: &Path) -> bool {
    path.extension().and_then(|x| x.to_str()).is_some_and(|x| {
        matches!(
            x.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff"
        )
    })
}

fn cache_key(path: &Path, meta: &std::fs::Metadata, resolution: u32) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok().hash(&mut h);
    resolution.hash(&mut h);
    format!("{:016x}.png", h.finish())
}

fn dimensions(w: u32, h: u32, limit: u32) -> (u32, u32) {
    let max = w.max(h);
    if max <= limit {
        return (w, h);
    }
    (
        (u64::from(w) * u64::from(limit) / u64::from(max)).max(1) as u32,
        (u64::from(h) * u64::from(limit) / u64::from(max)).max(1) as u32,
    )
}

fn checked_dimensions(w: u32, h: u32) -> Result<(u32, u32), String> {
    if w == 0
        || h == 0
        || w > MAX_DIMENSION
        || h > MAX_DIMENSION
        || u64::from(w) * u64::from(h) > MAX_PIXELS
    {
        return Err("invalid".into());
    }
    Ok((w, h))
}

// The image crate used here does not have GIF enabled. Read the logical
// screen size from its header; zgx's GIF decoder validates the complete file.
fn gif_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 10 || !matches!(&bytes[..6], b"GIF87a" | b"GIF89a") {
        return None;
    }
    Some((
        u16::from_le_bytes([bytes[6], bytes[7]]) as u32,
        u16::from_le_bytes([bytes[8], bytes[9]]) as u32,
    ))
}

fn source_dimensions(path: &Path) -> Result<(u32, u32), String> {
    let mut file = std::fs::File::open(path).map_err(|_| "invalid")?;
    let mut header = [0; 10];
    if file.read_exact(&mut header).is_ok() {
        if let Some((w, h)) = gif_dimensions(&header) {
            return checked_dimensions(w, h);
        }
    }
    let (w, h) = image::ImageReader::open(path)
        .map_err(|_| "invalid")?
        .with_guessed_format()
        .map_err(|_| "invalid")?
        .into_dimensions()
        .map_err(|_| "invalid")?;
    checked_dimensions(w, h)
}

fn valid_cached(path: &Path, width: u32, height: u32) -> bool {
    let Ok(mut reader) = image::ImageReader::open(path).and_then(|r| r.with_guessed_format())
    else {
        return false;
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(width);
    limits.max_image_height = Some(height);
    limits.max_alloc = Some(u64::from(width) * u64::from(height) * 8 + 1024 * 1024);
    reader.limits(limits);
    reader
        .decode()
        .is_ok_and(|image| image.width() == width && image.height() == height)
}

pub(crate) fn decode(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err("invalid".into());
    }
    let animated_format = is_animation_format(bytes);
    if animated_format {
        let decoded = zgx_gpu::assets::decode_image(bytes).map_err(|_| "invalid")?;
        let (w, h) = checked_dimensions(decoded.width(), decoded.height())?;
        return image::RgbaImage::from_raw(w, h, decoded.pixels().to_vec())
            .ok_or_else(|| "invalid".to_string());
    }
    let reader = || {
        image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|_| "invalid".to_string())
    };
    let (w, h) = reader()?.into_dimensions().map_err(|_| "invalid")?;
    checked_dimensions(w, h)?;
    let mut reader = reader()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DIMENSION);
    limits.max_image_height = Some(MAX_DIMENSION);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode().map_err(|_| "invalid")?.to_rgba8())
}

fn is_animation_format(bytes: &[u8]) -> bool {
    if gif_dimensions(bytes).is_some() {
        return true;
    }
    if !bytes.starts_with(b"RIFF") || bytes.get(8..12) != Some(b"WEBP") {
        return false;
    }
    image::codecs::webp::WebPDecoder::new(std::io::Cursor::new(bytes))
        .is_ok_and(|decoder| decoder.has_animation())
}

fn cached(path: &Path, cache: &Path, resolution: u32) -> Result<(PathBuf, u32, u32), String> {
    let meta = std::fs::metadata(path).map_err(|_| "not_found")?;
    if !meta.is_file() || meta.len() > MAX_SOURCE_BYTES {
        return Err("invalid".into());
    }
    let (w, h) = source_dimensions(path)?;
    let (nw, nh) = dimensions(w, h, resolution);
    let target = cache.join(cache_key(path, &meta, resolution));
    if valid_cached(&target, nw, nh) {
        return Ok((target, nw, nh));
    }
    let bytes = read_source(path)?;
    let image = decode(&bytes)?;
    let (w, h) = (image.width(), image.height());
    if w == 0
        || h == 0
        || w > MAX_DIMENSION
        || h > MAX_DIMENSION
        || u64::from(w) * u64::from(h) > MAX_PIXELS
    {
        return Err("invalid".into());
    }
    let (nw, nh) = dimensions(w, h, resolution);
    std::fs::create_dir_all(cache).map_err(|_| "failed")?;
    {
        let pixels = image;
        let pixels = if (w, h) == (nw, nh) {
            pixels
        } else {
            image::imageops::resize(&pixels, nw, nh, image::imageops::FilterType::CatmullRom)
        };
        let mut output = Vec::new();
        let mut encoder = png::Encoder::new(&mut output, nw, nh);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .and_then(|mut writer| writer.write_image_data(pixels.as_raw()))
            .map_err(|_| "failed")?;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let temporary = cache.join(format!(
            "{}.{}.{id}.tmp",
            cache_key(path, &meta, resolution),
            std::process::id()
        ));
        std::fs::write(&temporary, output).map_err(|_| "failed")?;
        if std::fs::rename(&temporary, &target).is_err() && !valid_cached(&target, nw, nh) {
            let _ = std::fs::remove_file(&temporary);
            return Err("failed".into());
        }
        let _ = std::fs::remove_file(temporary);
    }
    Ok((target, nw, nh))
}

/// Keep animation when its canvas fits; larger images use the raster cache.
fn render(path: &Path, cache: &Path, resolution: u32) -> Result<(PathBuf, u32, u32), String> {
    let meta = std::fs::metadata(path).map_err(|_| "not_found")?;
    if !meta.is_file() || meta.len() > MAX_SOURCE_BYTES {
        return Err("invalid".into());
    }
    let (w, h) = source_dimensions(path)?;
    if w <= resolution && h <= resolution {
        let mut file = std::fs::File::open(path).map_err(|_| "not_found")?;
        let mut header = [0; 12];
        if file.read_exact(&mut header).is_ok()
            && (gif_dimensions(&header).is_some()
                || (header.starts_with(b"RIFF") && &header[8..12] == b"WEBP"))
        {
            let bytes = read_source(path)?;
            if is_animation_format(&bytes) {
                let decoded = zgx_gpu::assets::decode_image(&bytes).map_err(|_| "invalid")?;
                if decoded.width() == w && decoded.height() == h {
                    return Ok((path.to_path_buf(), w, h));
                }
                return Err("invalid".into());
            }
        }
    }
    cached(path, cache, resolution)
}

fn read_source(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|_| "not_found")?;
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "failed")?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err("invalid".into());
    }
    Ok(bytes)
}

fn readable(path: &Path) -> bool {
    std::fs::File::open(path)
        .and_then(|file| file.metadata())
        .is_ok_and(|meta| meta.is_file())
}

fn scan(folder: &Path, cache: &Path) -> Result<Vec<serde_json::Value>, String> {
    let manifest = manifest(folder);
    let mut paths: Vec<_> = std::fs::read_dir(folder)
        .map_err(|_| "not_found")?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            supported(p)
                && p.metadata()
                    .is_ok_and(|meta| meta.is_file() && meta.len() <= IMPORT_MAX_BYTES)
        })
        .collect();
    paths.sort_by_cached_key(|p| {
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        (
            manifest.get(&name).map_or(usize::MAX, |e| e.0),
            name.to_lowercase(),
            name,
        )
    });
    let mut out = Vec::new();
    for path in paths {
        let Ok((thumbnail, _, _)) = render(&path, cache, PREVIEW) else {
            continue;
        };
        let Ok((w, h)) = source_dimensions(&path) else {
            continue;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let entry = manifest.get(name.as_ref()).map(|e| &e.1);
        let title = entry
            .and_then(|e| e.title.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
        out.push(json!({"path": path.to_string_lossy(), "thumbnail": thumbnail.to_string_lossy(), "title": title, "credit": entry.and_then(|e| e.credit.as_deref()), "source_url": entry.and_then(|e| e.source_url.as_deref()), "w": w, "h": h}));
        if out.len() == MAX_ENTRIES {
            break;
        }
    }
    Ok(out)
}

async fn worker<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, mut rx) = zgx::task::latest();
    std::thread::spawn(move || tx.send(f()));
    rx.recv().await
}

fn legacy(data: &Path) -> Option<serde_json::Value> {
    let mut bytes = Vec::new();
    std::fs::File::open(data.join("ui-settings.json"))
        .ok()?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 1024 * 1024 {
        return None;
    }
    let old: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    // Earth is a temporary override; keep its underlying photograph available
    // when migrating to zgx, where Earth starts off by default.
    let background = old.get("newThreadComposerBackground")?;
    let path = background.get("path")?.as_str()?;
    if !Path::new(path).is_absolute() {
        return None;
    }
    let kept =
        crate::settings::keep_legacy_wallpaper(path, &data.join("new-chat-backgrounds")).ok()?;
    let effect = old["newThreadBackgroundEffect"]
        .as_str()
        .filter(|s| matches!(*s, "none" | "dither" | "ascii" | "halftone" | "scanlines"))
        .unwrap_or("none");
    let adjustment = &background["adjustment"];
    let value = |key: &str, default: f64, min: f64, max: f64| {
        adjustment[key].as_f64().unwrap_or(default).clamp(min, max)
    };
    Some(
        json!({"path": kept.path, "name": background["name"].as_str().unwrap_or(&kept.name), "w": kept.w, "h": kept.h,
        "source": old["wallpaperSource"].as_str(), "folder": old["wallpaperFolder"].as_str(), "effect": effect,
        "x": value("focalX", 0.5, 0.0, 1.0), "y": value("focalY", 0.5, 0.0, 1.0), "zoom": value("zoom", 1.0, 1.0, 4.0)}),
    )
}

pub fn install(host: &ScriptHost, dialogs: zgx_desktop::FileDialogs) {
    host.async_action("wallpaper.choose_folder", move |args| {
        let dialogs = dialogs.clone();
        let title = args
            .field("title")
            .map(crate::auth::text)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Choose a Folder".into());
        async move {
            let path = dialogs
                .open_folder(zgx_desktop::FileDialogOptions::new(title))
                .await
                .map_err(|e| e.to_string())?;
            Ok(path
                .map(|p| Value::from(p.to_string_lossy().as_ref()))
                .unwrap_or(Value::Nil))
        }
    });
    host.async_action("wallpaper.legacy", |_| async {
        let data = crate::engine::data_dir().ok_or("failed")?;
        Ok(worker(move || legacy(&data))
            .await
            .flatten()
            .as_ref()
            .map(crate::plugins::json_value)
            .unwrap_or(Value::Nil))
    });
    host.async_action("wallpaper.library", |args| {
        let folder = args
            .field("folder")
            .map(crate::auth::text)
            .unwrap_or_default();
        async move {
            let data = crate::engine::data_dir().ok_or("failed")?;
            let result = worker(move || {
                let folder = if folder.is_empty() {
                    std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .map(|home| home.join("Pictures/Zeron-Wallpapers/NASA-Moon"))
                        .filter(|p| p.is_dir())
                } else {
                    Some(PathBuf::from(folder))
                };
                let Some(folder) = folder else {
                    return Ok(json!({"folder": "", "entries": []}));
                };
                if !folder.is_absolute() {
                    return Err("invalid".to_string());
                }
                let entries = scan(&folder, &data.join("cache/wallpaper-thumbnails"))?;
                Ok(json!({"folder": folder.to_string_lossy(), "entries": entries}))
            })
            .await
            .ok_or("failed")??;
            Ok(crate::plugins::json_value(&result))
        }
    });
    host.async_action("wallpaper.render", |args| {
        let path = args
            .field("path")
            .map(crate::auth::text)
            .unwrap_or_default();
        let effect = args
            .field("effect")
            .map(crate::auth::text)
            .unwrap_or_default();
        async move {
            if !Path::new(&path).is_absolute() {
                return Err("invalid".into());
            }
            let data = crate::engine::data_dir().ok_or("failed")?;
            let resolution = if effect == "none" { 4096 } else { 2048 };
            let result = worker(move || {
                let path = Path::new(&path);
                if !readable(path) {
                    return json!({"readable": false});
                }
                match render(path, &data.join("cache/wallpaper-renders"), resolution) {
                    Ok((path, w, h)) => {
                        json!({"readable": true, "path": path.to_string_lossy(), "w": w, "h": h})
                    }
                    Err(error) => json!({"readable": true, "error": error}),
                }
            })
            .await
            .ok_or("failed")?;
            Ok(crate::plugins::json_value(&result))
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    // A generated 3×2 red GIF, created independently of the user's library.
    const GIF: &[u8] = &[
        71, 73, 70, 56, 55, 97, 3, 0, 2, 0, 129, 0, 0, 255, 10, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 44,
        0, 0, 0, 0, 3, 0, 2, 0, 0, 8, 6, 0, 1, 8, 28, 24, 16, 0, 59,
    ];
    // Generated 3×2 GIF with two different frames and a looping extension.
    const ANIMATED_GIF: &[u8] = &[
        71, 73, 70, 56, 57, 97, 3, 0, 2, 0, 129, 0, 0, 255, 10, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 33,
        255, 11, 78, 69, 84, 83, 67, 65, 80, 69, 50, 46, 48, 3, 1, 0, 0, 0, 33, 249, 4, 0, 12, 0,
        0, 0, 44, 0, 0, 0, 0, 3, 0, 2, 0, 0, 8, 6, 0, 1, 8, 28, 24, 16, 0, 33, 249, 4, 1, 12, 0, 1,
        0, 44, 0, 0, 0, 0, 3, 0, 2, 0, 129, 20, 10, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 6, 0, 1, 8,
        28, 24, 16, 0, 59,
    ];
    // Generated 4×4, two-frame animated WebP, using only test-local data.
    const ANIMATED_WEBP: &[u8] = &[
        82, 73, 70, 70, 132, 0, 0, 0, 87, 69, 66, 80, 86, 80, 56, 88, 10, 0, 0, 0, 2, 0, 0, 0, 3,
        0, 0, 3, 0, 0, 65, 78, 73, 77, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 65, 78, 77, 70, 40, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 3, 0, 0, 3, 0, 0, 100, 0, 0, 2, 86, 80, 56, 76, 15, 0, 0, 0, 47, 3, 192,
        0, 0, 7, 16, 253, 143, 254, 7, 34, 162, 255, 1, 0, 65, 78, 77, 70, 40, 0, 0, 0, 0, 0, 0, 0,
        0, 0, 3, 0, 0, 3, 0, 0, 200, 0, 0, 0, 86, 80, 56, 76, 15, 0, 0, 0, 47, 3, 192, 0, 0, 7, 16,
        209, 255, 254, 7, 34, 162, 255, 1, 0,
    ];

    #[test]
    fn animated_webp_keeps_source_when_it_fits_and_rasterizes_when_it_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("animated.webp");
        let cache = dir.path().join("cache");
        std::fs::write(&source, ANIMATED_WEBP).unwrap();
        let decoded = zgx_gpu::assets::decode_image(ANIMATED_WEBP).unwrap();
        assert_eq!(decoded.animation().unwrap().len(), 2);
        for limit in [2048, 4096] {
            assert_eq!(
                render(&source, &cache, limit).unwrap(),
                (source.clone(), 4, 4)
            );
        }
        let (bounded, w, h) = render(&source, &cache, 2).unwrap();
        assert_ne!(bounded, source);
        assert_eq!(image::image_dimensions(bounded).unwrap(), (w, h));
        assert_eq!((w, h), (2, 2));
    }

    #[test]
    fn old_large_managed_wallpaper_renders_but_new_import_rejects_it() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("existing.png");
        image(&source, 8, 4);
        // PNG readers allow trailing bytes, creating a valid 30 MiB legacy file.
        let file = std::fs::OpenOptions::new()
            .append(true)
            .open(&source)
            .unwrap();
        file.set_len(30 * 1024 * 1024).unwrap();
        assert!(readable(&source));
        assert!(
            crate::settings::keep_wallpaper(
                source.to_str().unwrap(),
                &dir.path().join("new"),
                None
            )
            .is_err()
        );
        let (shown, w, h) = render(&source, &dir.path().join("cache"), 4096).unwrap();
        assert_eq!((w, h), (8, 4));
        assert_eq!(image::image_dimensions(shown).unwrap(), (8, 4));
        let kept = crate::settings::keep_legacy_wallpaper(
            source.to_str().unwrap(),
            &dir.path().join("legacy"),
        )
        .unwrap();
        assert_eq!(
            std::fs::metadata(kept.path).unwrap().len(),
            30 * 1024 * 1024
        );
    }

    #[test]
    fn readability_does_not_decode_the_wallpaper() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unreadable-image.jpg");
        std::fs::write(&path, b"file exists but is not an image").unwrap();
        assert!(readable(&path));
        assert!(render(&path, &dir.path().join("cache"), 4096).is_err());
        assert!(!readable(&dir.path().join("missing.jpg")));
        assert!(!readable(dir.path()));
    }

    #[test]
    fn large_jpeg_is_readable_and_renders_within_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.jpg");
        let image = image::RgbImage::from_pixel(5760, 3240, image::Rgb([71, 83, 95]));
        image.save(&path).unwrap();
        drop(image);
        assert!(readable(&path));
        let (shown, w, h) = render(&path, &dir.path().join("cache"), 4096).unwrap();
        assert_eq!((w, h), (4096, 2304));
        assert_eq!(image::image_dimensions(shown).unwrap(), (w, h));
    }

    #[test]
    fn animated_gif_keeps_original_only_when_it_fits_the_treatment() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("animated.gif");
        let cache = dir.path().join("cache");
        std::fs::write(&source, ANIMATED_GIF).unwrap();
        let decoded = zgx_gpu::assets::decode_image(ANIMATED_GIF).unwrap();
        assert_eq!(decoded.animation().unwrap().len(), 2);
        for limit in [2048, 4096] {
            let (shown, w, h) = render(&source, &cache, limit).unwrap();
            assert_eq!((shown, w, h), (source.clone(), 3, 2));
        }

        // Enlarge the logical canvas, keeping the two tiny generated frames.
        let mut large = ANIMATED_GIF.to_vec();
        large[6..8].copy_from_slice(&4097u16.to_le_bytes());
        std::fs::write(&source, large).unwrap();
        for limit in [2048, 4096] {
            let (shown, w, h) = render(&source, &cache, limit).unwrap();
            assert_ne!(shown, source);
            assert_eq!(w, limit);
            assert!(h <= 2);
            assert_eq!(image::image_dimensions(shown).unwrap(), (w, h));
        }
        // The bounds differ between original and filtered treatments.
        let mut intermediate = ANIMATED_GIF.to_vec();
        intermediate[6..8].copy_from_slice(&3000u16.to_le_bytes());
        std::fs::write(&source, intermediate).unwrap();
        assert_eq!(render(&source, &cache, 4096).unwrap().0, source);
        assert_ne!(render(&source, &cache, 2048).unwrap().0, source);
    }
    fn image(path: &Path, w: u32, h: u32) {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, w, h);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[1, 2, 3, 255].repeat((w * h) as usize))
            .unwrap();
        std::fs::write(path, out).unwrap();
    }
    #[test]
    fn gif_import_scan_cache_and_legacy_migration() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("images");
        let data = dir.path().join("data");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&data).unwrap();
        let source = folder.join("moon.gif");
        std::fs::write(&source, GIF).unwrap();
        let decoded = decode(GIF).unwrap();
        assert_eq!(decoded.dimensions(), (3, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [255, 10, 20, 255]);
        let kept =
            crate::settings::keep_wallpaper(source.to_str().unwrap(), &data.join("managed"), None)
                .unwrap();
        assert_eq!((kept.w, kept.h), (3, 2));
        assert_eq!(std::fs::read(&kept.path).unwrap(), GIF);
        let entries = scan(&folder, &data.join("thumbnails")).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            (entries[0]["w"].as_u64(), entries[0]["h"].as_u64()),
            (Some(3), Some(2))
        );
        let (render, w, h) = cached(Path::new(&kept.path), &data.join("renders"), 2048).unwrap();
        assert_eq!(image::image_dimensions(render).unwrap(), (w, h));
        std::fs::write(
            data.join("ui-settings.json"),
            serde_json::to_vec(&json!({
                "newThreadComposerBackground": {"path": source, "name": "Moon"},
                "newThreadBackgroundEffect": "none", "asciiEarthEnabled": false
            }))
            .unwrap(),
        )
        .unwrap();
        let migrated = legacy(&data).unwrap();
        assert_eq!(
            (migrated["w"].as_u64(), migrated["h"].as_u64()),
            (Some(3), Some(2))
        );
        assert_eq!(
            std::fs::read(migrated["path"].as_str().unwrap()).unwrap(),
            GIF
        );
        assert!(decode(&GIF[..10]).is_err());
    }
    #[test]
    fn gallery_excludes_valid_images_over_the_import_limit() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("images");
        std::fs::create_dir(&folder).unwrap();
        let large = folder.join("a-large.png");
        image(&large, 8, 4);
        // A valid image under the managed-display allowance, but too big to import.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&large)
            .unwrap()
            .set_len(30 * 1024 * 1024)
            .unwrap();
        let small = folder.join("z-small.png");
        image(&small, 8, 4);

        let cache = dir.path().join("cache");
        let entries = scan(&folder, &cache).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["path"], small.to_string_lossy().as_ref());

        // Oversized candidates sorted first must not consume the gallery's slots.
        for i in 1..MAX_ENTRIES {
            std::fs::hard_link(&large, folder.join(format!("a-large-{i}.png"))).unwrap();
        }
        assert_eq!(scan(&folder, &cache).unwrap(), entries);
    }
    #[test]
    fn scan_manifest_order_fallback_and_limits() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("images");
        std::fs::create_dir(&folder).unwrap();
        image(&folder.join("a.png"), 30, 20);
        image(&folder.join("b.png"), 40, 20);
        std::fs::write(folder.join("broken.png"), b"bad").unwrap();
        std::fs::File::create(folder.join("large.png"))
            .unwrap()
            .set_len(IMPORT_MAX_BYTES + 1)
            .unwrap();
        assert!(
            crate::settings::keep_wallpaper(
                folder.join("large.png").to_str().unwrap(),
                &dir.path().join("managed"),
                None,
            )
            .is_err()
        );
        std::fs::write(folder.join("wallpapers.json"), r#"{"version":1,"wallpapers":[{"file":"../a.png","title":"unsafe"},{"file":"b.png","title":"Moon","credit":"NASA","sourceUrl":"https://example.test"}]}"#).unwrap();
        let entries = scan(&folder, &dir.path().join("cache")).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0]["title"], "Moon");
        assert_eq!(entries[0]["credit"], "NASA");
        assert_eq!(entries[0]["source_url"], "https://example.test");
        assert_eq!(entries[0]["w"], 40);
        assert_eq!(entries[1]["title"], "a");
        assert!(Path::new(entries[0]["thumbnail"].as_str().unwrap()).is_file());
        std::fs::remove_file(folder.join("wallpapers.json")).unwrap();
        assert_eq!(
            scan(&folder, &dir.path().join("cache")).unwrap()[0]["title"],
            "a"
        );
    }
    #[test]
    fn malformed_manifest_and_duplicate_entries_are_safe() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("wallpapers.json");
        std::fs::write(&file, b"{").unwrap();
        assert!(manifest(dir.path()).is_empty());
        std::fs::write(&file, r#"{"version":2,"wallpapers":[{"file":"a.png"}]}"#).unwrap();
        assert!(manifest(dir.path()).is_empty());
        std::fs::write(&file, r#"{"version":1,"wallpapers":[{"file":"a.png","title":"first"},{"file":"a.png","title":"second"},{"file":"../b.png"}]}"#).unwrap();
        let entries = manifest(dir.path());
        assert_eq!(entries.len(), 1);
        assert_eq!(entries["a.png"].1.title.as_deref(), Some("first"));
    }
    #[test]
    fn previews_are_reused_repaired_and_refreshed() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("image.png");
        let cache = dir.path().join("cache");
        image(&source, 8, 4);
        let first = cached(&source, &cache, PREVIEW).unwrap().0;
        let before = std::fs::metadata(&first).unwrap().modified().unwrap();
        assert_eq!(cached(&source, &cache, PREVIEW).unwrap().0, first);
        assert_eq!(
            std::fs::metadata(&first).unwrap().modified().unwrap(),
            before
        );
        std::fs::write(&first, b"broken").unwrap();
        assert_eq!(cached(&source, &cache, PREVIEW).unwrap().0, first);
        assert!(valid_cached(&first, 8, 4));
        image(&source, 10, 4);
        let changed = cached(&source, &cache, PREVIEW).unwrap().0;
        assert_ne!(changed, first);
    }
    #[test]
    fn cache_distinguishes_resolution_and_never_upscales() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("test.png");
        image(&source, 8, 4);
        let meta = std::fs::metadata(&source).unwrap();
        assert_ne!(
            cache_key(&source, &meta, 2048),
            cache_key(&source, &meta, 4096)
        );
        assert_eq!(dimensions(5760, 3240, 4096), (4096, 2304));
        assert_eq!(dimensions(5760, 3240, 2048), (2048, 1152));
        assert_eq!(
            cached(&source, &dir.path().join("cache"), 4096).unwrap().1,
            8
        );
        // Exercise the actual resize/encode path with a generated wide image.
        image(&source, 4608, 18);
        for limit in [4096, 2048] {
            let (path, w, h) = cached(&source, &dir.path().join("cache"), limit).unwrap();
            assert_eq!(w, limit);
            assert_eq!(image::image_dimensions(path).unwrap(), (w, h));
            assert!(h <= 18);
        }
    }
    #[test]
    fn legacy_import_preserves_the_photo_beneath_earth() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("moon.png");
        image(&source, 8, 4);
        let config = dir.path().join("ui-settings.json");
        let mut old = json!({"newThreadComposerBackground": {"path": source, "name": "Moon", "adjustment": {"focalX": 0.2, "focalY": 0.7, "zoom": 2}}, "wallpaperSource": source, "wallpaperFolder": dir.path(), "newThreadBackgroundEffect": "none", "asciiEarthEnabled": false});
        std::fs::write(&config, serde_json::to_vec(&old).unwrap()).unwrap();
        let result = legacy(dir.path()).unwrap();
        assert_eq!(result["name"], "Moon");
        assert_eq!(result["source"], source.to_string_lossy().as_ref());
        assert_eq!(result["x"], 0.2);
        assert_eq!(result["effect"], "none");
        assert!(Path::new(result["path"].as_str().unwrap()).is_file());
        old["asciiEarthEnabled"] = json!(true);
        std::fs::write(&config, serde_json::to_vec(&old).unwrap()).unwrap();
        assert_eq!(legacy(dir.path()).unwrap()["source"], result["source"]);
    }
}
