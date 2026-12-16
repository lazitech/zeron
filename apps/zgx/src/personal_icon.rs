//! Supply zgx's X11 icon-theme lookup with the personal app icon. Wayland
//! compositors use the packaged desktop entry's icon instead.
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

// Nearest-neighbour 64px copy of dist/zeron.png, retaining its pixel art.
const ICON: &[u8] = include_bytes!("../ui/assets/personal-moon-64.png");

pub struct IconDir(PathBuf);

impl Drop for IconDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write_icons(root: &Path, executable: &str) -> std::io::Result<()> {
    let icons = root.join("icons/hicolor/64x64/apps");
    std::fs::create_dir_all(&icons)?;
    std::fs::write(icons.join("zeron.png"), ICON)?;
    // zgx's X11 icon lookup uses the application ID even when desktop_id is set.
    std::fs::write(icons.join("sh.zeron.app.png"), ICON)?;
    // Executable names are not paths; this is the name zgx uses for dev builds.
    if !executable.is_empty() && !executable.contains('/') && executable != "zeron" {
        std::fs::write(icons.join(format!("{executable}.png")), ICON)?;
    }
    Ok(())
}

/// Called before starting any threads. This prepends a private temporary icon
/// theme directory while retaining the normal system search paths.
pub fn prepare() -> Option<IconDir> {
    let executable = std::env::current_exe()
        .ok()?
        .file_stem()?
        .to_string_lossy()
        .into_owned();
    let mut root = None;
    for n in 0..100 {
        let candidate = std::env::temp_dir().join(format!("zeron-icon-{}-{n}", std::process::id()));
        match std::fs::create_dir(&candidate) {
            Ok(()) => {
                root = Some(candidate);
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    let guard = IconDir(root?);
    if write_icons(&guard.0, &executable).is_err() {
        return None;
    }
    let mut dirs = OsString::from(&guard.0);
    dirs.push(":");
    dirs.push(
        std::env::var_os("XDG_DATA_DIRS")
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".into()),
    );
    // main calls this before the desktop or any worker thread starts.
    unsafe { std::env::set_var("XDG_DATA_DIRS", dirs) };
    Some(guard)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_window_icon_names_use_the_packaged_pixel_moon() {
        let root = std::env::temp_dir().join(format!("zeron-icon-test-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        write_icons(&root, "zeron-zgx").unwrap();
        let icons = root.join("icons/hicolor/64x64/apps");
        for name in ["zeron.png", "sh.zeron.app.png", "zeron-zgx.png"] {
            assert_eq!(std::fs::read(icons.join(name)).unwrap(), ICON);
        }
        let source =
            zgx_gpu::assets::decode_image(include_bytes!("../../../dist/zeron.png")).unwrap();
        let small = zgx_gpu::assets::decode_image(ICON).unwrap();
        assert_eq!((source.width(), source.height()), (1024, 1024));
        assert_eq!((small.width(), small.height()), (64, 64));
        for y in 0..64usize {
            for x in 0..64usize {
                let src = ((y * 16 + 8) * 1024 + x * 16 + 8) * 4;
                let dst = (y * 64 + x) * 4;
                assert_eq!(
                    &source.pixels()[src..src + 4],
                    &small.pixels()[dst..dst + 4]
                );
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
