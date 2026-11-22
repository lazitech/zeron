//! Folder-backed wallpaper gallery. Source images and thumbnails are decoded
//! on a background executor rather than while the settings view is rendered.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::{BufReader, Read};
use std::path::{Component, Path, PathBuf};

use gpui::{App, Global};
use serde::Deserialize;

const MAX_ENTRIES: usize = 48;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
const MAX_IMAGE_DIMENSION: u32 = 16_384;
const MAX_IMAGE_ALLOC: u64 = 512 * 1024 * 1024;
const THUMBNAIL_WIDTH: u32 = 400;
const THUMBNAIL_HEIGHT: u32 = 225;

#[derive(Debug, Clone)]
pub struct WallpaperEntry {
    pub path: PathBuf,
    pub thumbnail: PathBuf,
    pub title: String,
    pub credit: Option<String>,
    pub source_url: Option<String>,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone)]
pub enum LibraryView {
    NoFolder,
    Loading,
    Ready(Vec<WallpaperEntry>),
    Failed(String),
}

#[derive(Clone, PartialEq, Eq)]
struct LibraryKey {
    folder: Option<PathBuf>,
    data_dir: PathBuf,
}

impl LibraryKey {
    fn current(cx: &App) -> Self {
        Self {
            folder: super::current(cx).wallpaper_folder,
            data_dir: cx
                .try_global::<super::SettingsStore>()
                .map(|store| store.data_dir.clone())
                .unwrap_or_default(),
        }
    }
}

#[derive(Default)]
struct LibraryState {
    key: Option<LibraryKey>,
    generation: u64,
    view: Option<LibraryView>,
}

impl Global for LibraryState {}

/// Start a scan once for each folder and return its latest available view.
pub fn current(cx: &mut App) -> LibraryView {
    let key = LibraryKey::current(cx);
    if cx.try_global::<LibraryState>().is_none() {
        cx.set_global(LibraryState::default());
    }
    let start = {
        let state = cx.global_mut::<LibraryState>();
        if state.key.as_ref() != Some(&key) {
            state.generation = state.generation.wrapping_add(1);
            state.key = Some(key.clone());
            state.view = Some(if key.folder.is_some() {
                LibraryView::Loading
            } else {
                LibraryView::NoFolder
            });
            key.folder.as_ref().map(|_| state.generation)
        } else {
            None
        }
    };

    if let Some(generation) = start {
        let scan_key = key.clone();
        let worker = cx
            .background_executor()
            .spawn(async move { scan(scan_key.folder.as_deref().unwrap(), &scan_key.data_dir) });
        cx.spawn(async move |cx| {
            let result = worker.await;
            cx.update(|cx| {
                if LibraryKey::current(cx) != key {
                    return;
                }
                let state = cx.global_mut::<LibraryState>();
                if state.generation != generation || state.key.as_ref() != Some(&key) {
                    return;
                }
                state.view = Some(match result {
                    Ok(entries) => LibraryView::Ready(entries),
                    Err(message) => LibraryView::Failed(message),
                });
                cx.refresh_windows();
            });
        })
        .detach();
    }

    cx.global::<LibraryState>()
        .view
        .clone()
        .unwrap_or(LibraryView::NoFolder)
}

/// Rescan the current folder after its contents have changed.
pub fn refresh(cx: &mut App) {
    if cx.has_global::<LibraryState>() {
        let state = cx.global_mut::<LibraryState>();
        state.generation = state.generation.wrapping_add(1);
        state.key = None;
    }
    let _ = current(cx);
    cx.refresh_windows();
}

/// Import the selected wallpaper through the existing settings workflow.
pub fn select(path: &Path, cx: &mut App) -> Result<(), String> {
    super::install_new_thread_composer_background(path, cx)?;
    super::set_ascii_earth_enabled(false, cx);
    Ok(())
}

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
    let Ok(file) = std::fs::File::open(folder.join("wallpapers.json")) else {
        return HashMap::new();
    };
    let mut bytes = Vec::new();
    if file
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_MANIFEST_BYTES
    {
        return HashMap::new();
    }
    let Ok(manifest) = serde_json::from_slice::<Manifest>(&bytes) else {
        return HashMap::new();
    };
    if manifest.version != Some(1) {
        return HashMap::new();
    }
    let mut entries = HashMap::new();
    for (index, entry) in manifest.wallpapers.into_iter().enumerate() {
        let mut components = Path::new(&entry.file).components();
        if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
            continue;
        }
        entries.entry(entry.file.clone()).or_insert((index, entry));
    }
    entries
}

fn supported(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff"
            )
        })
}

fn scan(folder: &Path, data_dir: &Path) -> Result<Vec<WallpaperEntry>, String> {
    let entries = std::fs::read_dir(folder).map_err(|_| {
        "Unable to read the wallpaper folder. Choose an accessible folder in Appearance."
            .to_string()
    })?;
    let manifest = manifest(folder);
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| supported(path) && path.is_file())
        .collect();
    paths.sort_by_cached_key(|path| {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let index = manifest.get(&name).map_or(usize::MAX, |(index, _)| *index);
        (index, name.to_lowercase(), name)
    });

    if paths.is_empty() {
        return Ok(Vec::new());
    }
    let cache = data_dir.join("cache/wallpaper-thumbnails");
    std::fs::create_dir_all(&cache).map_err(|_| {
        "Unable to save wallpaper previews. Check Zeron's data folder permissions.".to_string()
    })?;
    let mut result = Vec::new();
    for path in paths {
        let name = path.file_name().and_then(|name| name.to_str());
        let metadata = name.and_then(|name| manifest.get(name).map(|(_, entry)| entry));
        if let Some(entry) = load_entry(&path, &cache, metadata)? {
            result.push(entry);
            if result.len() == MAX_ENTRIES {
                break;
            }
        }
    }
    Ok(result)
}

fn open_image(path: &Path) -> Option<image::ImageReader<BufReader<std::fs::File>>> {
    image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()
}

fn source_limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIMENSION);
    limits.max_image_height = Some(MAX_IMAGE_DIMENSION);
    limits.max_alloc = Some(MAX_IMAGE_ALLOC);
    limits
}

fn valid_thumbnail(path: &Path) -> bool {
    let Some(mut reader) = open_image(path) else {
        return false;
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(THUMBNAIL_WIDTH);
    limits.max_image_height = Some(THUMBNAIL_HEIGHT);
    limits.max_alloc = Some(2 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().is_ok()
}

fn load_entry(
    path: &Path,
    cache: &Path,
    metadata: Option<&ManifestEntry>,
) -> Result<Option<WallpaperEntry>, String> {
    let Ok(file_metadata) = std::fs::metadata(path) else {
        return Ok(None);
    };
    if !file_metadata.is_file() || file_metadata.len() > crate::attachments::MAX_ATTACHMENT_BYTES {
        return Ok(None);
    }
    let Some(mut reader) = open_image(path) else {
        return Ok(None);
    };
    reader.limits(source_limits());
    let Ok((width, height)) = reader.into_dimensions() else {
        return Ok(None);
    };
    if width == 0
        || height == 0
        || width > MAX_IMAGE_DIMENSION
        || height > MAX_IMAGE_DIMENSION
        || u64::from(width) * u64::from(height) * 4 > MAX_IMAGE_ALLOC
    {
        return Ok(None);
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    file_metadata.len().hash(&mut hasher);
    file_metadata.modified().ok().hash(&mut hasher);
    let thumbnail = cache.join(format!("{:016x}.jpg", hasher.finish()));
    if !valid_thumbnail(&thumbnail) {
        let Some(mut reader) = open_image(path) else {
            return Ok(None);
        };
        reader.limits(source_limits());
        let Ok(image) = reader.decode() else {
            return Ok(None);
        };
        let image = image.thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT).to_rgb8();
        let temporary = cache.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        let write = std::fs::File::create(&temporary)
            .map_err(image::ImageError::IoError)
            .and_then(|mut file| {
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 82)
                    .encode_image(&image)
            });
        if write.is_err()
            || (std::fs::rename(&temporary, &thumbnail).is_err() && !valid_thumbnail(&thumbnail))
        {
            let _ = std::fs::remove_file(&temporary);
            return Err(
                "Unable to save wallpaper previews. Check Zeron's data folder permissions."
                    .to_string(),
            );
        }
        let _ = std::fs::remove_file(&temporary);
    }

    let title = metadata
        .and_then(|entry| entry.title.as_deref())
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Wallpaper".into())
        });
    Ok(Some(WallpaperEntry {
        path: path.to_path_buf(),
        thumbnail,
        title,
        credit: metadata.and_then(|entry| entry.credit.clone()),
        source_url: metadata.and_then(|entry| entry.source_url.clone()),
        width,
        height,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(path: &Path, width: u32, color: [u8; 4]) {
        image::RgbaImage::from_pixel(width, 8, image::Rgba(color))
            .save(path)
            .unwrap();
    }

    #[test]
    fn scan_uses_manifest_order_and_ignores_invalid_images_and_paths() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("images");
        std::fs::create_dir(&folder).unwrap();
        image(&folder.join("a.png"), 10, [12, 34, 56, 255]);
        image(&folder.join("b.png"), 12, [78, 90, 12, 255]);
        image(&folder.join("z.png"), 14, [34, 56, 78, 255]);
        std::fs::write(folder.join("broken.jpg"), b"not an image").unwrap();
        std::fs::write(folder.join("ignore.txt"), b"not an image").unwrap();
        let oversized = std::fs::File::create(folder.join("oversized.png")).unwrap();
        oversized
            .set_len(crate::attachments::MAX_ATTACHMENT_BYTES + 1)
            .unwrap();
        std::fs::create_dir(folder.join("nested")).unwrap();
        image(&folder.join("nested/hidden.png"), 10, [1, 2, 3, 255]);
        std::fs::write(
            folder.join("wallpapers.json"),
            r#"{"version":1,"wallpapers":[
                {"file":"../a.png","title":"Unsafe"},
                {"file":"b.png","title":"Second photo","credit":"NASA","sourceUrl":"https://example.test"},
                {"file":"a.png","title":"First photo"},
                {"file":"b.png","title":"Duplicate"}
            ]}"#,
        )
        .unwrap();
        let entries = scan(&folder, &dir.path().join("data")).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].title, "Second photo");
        assert_eq!(entries[0].credit.as_deref(), Some("NASA"));
        assert_eq!(
            entries[0].source_url.as_deref(),
            Some("https://example.test")
        );
        assert_eq!((entries[0].width, entries[0].height), (12, 8));
        assert_eq!(entries[1].title, "First photo");
        assert_eq!(entries[2].title, "z");
        assert!(
            entries
                .iter()
                .all(|entry| valid_thumbnail(&entry.thumbnail))
        );
    }

    #[test]
    fn scan_reuses_thumbnails_and_refreshes_when_source_changes() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("images");
        let data = dir.path().join("data");
        std::fs::create_dir(&folder).unwrap();
        let source = folder.join("photo.png");
        image(&source, 10, [12, 34, 56, 255]);
        let first = scan(&folder, &data).unwrap().remove(0);
        image::RgbImage::from_pixel(2, 2, image::Rgb([10, 240, 10]))
            .save(&first.thumbnail)
            .unwrap();
        let second = scan(&folder, &data).unwrap().remove(0);
        assert_eq!(second.thumbnail, first.thumbnail);
        assert_eq!(image::image_dimensions(&second.thumbnail).unwrap(), (2, 2));
        image(&source, 15, [12, 34, 56, 255]);
        let third = scan(&folder, &data).unwrap().remove(0);
        assert_ne!(third.thumbnail, first.thumbnail);
        assert_eq!((third.width, third.height), (15, 8));
    }

    #[gpui::test]
    fn selection_is_persisted_and_disables_earth_only_on_success(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("photo.png");
        let data = dir.path().join("data");
        image(&source, 10, [12, 34, 56, 255]);
        cx.update(|cx| {
            super::super::init(
                super::super::UiSettings {
                    ascii_earth_enabled: true,
                    ..Default::default()
                },
                &data,
                cx,
            );
            assert!(select(&dir.path().join("missing.png"), cx).is_err());
            assert!(super::super::current(cx).ascii_earth_enabled);
            select(&source, cx).unwrap();
            let settings = super::super::current(cx);
            assert!(!settings.ascii_earth_enabled);
            assert_eq!(settings.wallpaper_source.as_ref(), Some(&source));
            assert!(
                Path::new(
                    &settings
                        .new_thread_composer_background
                        .as_ref()
                        .unwrap()
                        .path
                )
                .is_file()
            );
            assert_eq!(super::super::UiSettings::load(&data), settings);
        });
    }

    #[gpui::test]
    fn changing_folders_discards_stale_scan_results(cx: &mut gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        image(&first.join("first.png"), 10, [1, 2, 3, 255]);
        image(&second.join("second.png"), 10, [4, 5, 6, 255]);
        cx.update(|cx| {
            super::super::init(
                super::super::UiSettings {
                    wallpaper_folder: Some(first.clone()),
                    ..Default::default()
                },
                dir.path().join("data"),
                cx,
            );
            assert!(matches!(current(cx), LibraryView::Loading));
            super::super::update(super::super::SavePolicy::Immediate, cx, |settings| {
                settings.wallpaper_folder = Some(second.clone());
            });
            assert!(matches!(current(cx), LibraryView::Loading));
        });
        cx.run_until_parked();
        cx.update(|cx| match current(cx) {
            LibraryView::Ready(entries) => {
                assert_eq!(entries.len(), 1);
                assert_eq!(entries[0].path, second.join("second.png"));
            }
            other => panic!("expected the second folder, got {other:?}"),
        });
    }
}
