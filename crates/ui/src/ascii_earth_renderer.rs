//! A bounded, CPU-rendered ASCII projection of an equirectangular Earth map.
//!
//! Rendering produces ordinary RGBA pixels. The GPUI upload path is responsible
//! for converting them to its native channel order.

use anyhow::{Context as _, ensure};
use image::{RgbImage, Rgba, RgbaImage};
use std::f32::consts::{PI, TAU};
use std::io::Cursor;

const SIZE: u32 = 640;
const CELL_WIDTH: u32 = 6;
const CELL_HEIGHT: u32 = 9;
const RADIUS: f32 = 298.0;
const CAMERA_LATITUDE: f32 = 12.0 * PI / 180.0;
const INITIAL_LONGITUDE: f32 = 35.0 * PI / 180.0;
const MAX_TEXTURE_BYTES: usize = 4 * 1024 * 1024;

// Increasingly dense 5x7 character glyphs, with a blank pixel between cells.
const GLYPHS: [[u8; 7]; 10] = [
    [0, 0, 0, 0, 0, 0, 0],
    [0, 0, 0, 0, 0, 4, 0],
    [0, 4, 0, 0, 4, 0, 0],
    [0, 0, 0, 14, 0, 0, 0],
    [0, 0, 14, 0, 14, 0, 0],
    [0, 4, 4, 31, 4, 4, 0],
    [0, 21, 14, 31, 14, 21, 0],
    [10, 10, 31, 10, 31, 10, 10],
    [17, 19, 6, 4, 12, 25, 17],
    [14, 17, 23, 21, 23, 16, 14],
];

/// Decode a 2:1 world texture without allowing oversized downloads or images.
pub(crate) fn decode_texture(bytes: &[u8]) -> anyhow::Result<RgbImage> {
    ensure!(
        !bytes.is_empty() && bytes.len() <= MAX_TEXTURE_BYTES,
        "invalid Earth texture size"
    );
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .context("unrecognized Earth texture")?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(2048);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    let texture = reader
        .decode()
        .context("could not decode Earth texture")?
        .to_rgb8();
    ensure!(
        texture.width() >= 64 && texture.height() >= 32,
        "Earth texture is too small"
    );
    ensure!(
        texture.width() == texture.height() * 2,
        "Earth texture must have a 2:1 aspect ratio"
    );
    Ok(texture)
}

/// Convert a point on the front of the globe to normalized world-map coordinates.
fn project(x: f32, y: f32, phase: f32) -> Option<(f32, f32, f32)> {
    let distance = x * x + y * y;
    if distance > 1.0 {
        return None;
    }
    let z = (1.0 - distance).max(0.0).sqrt();
    let north = y * CAMERA_LATITUDE.cos() + z * CAMERA_LATITUDE.sin();
    let forward = z * CAMERA_LATITUDE.cos() - y * CAMERA_LATITUDE.sin();
    let latitude = north.clamp(-1.0, 1.0).asin();
    let longitude = INITIAL_LONGITUDE + phase.rem_euclid(1.0) * TAU + x.atan2(forward);
    let u = (longitude / TAU + 0.5).rem_euclid(1.0);
    let v = (0.5 - latitude / PI).clamp(0.0, 1.0);
    let illumination = (x * -0.28 + y * 0.38 + z * 0.88).clamp(0.0, 1.0);
    Some((u, v, illumination))
}

/// Render one transparent, square frame; phase wraps after one revolution.
pub(crate) fn render(texture: &RgbImage, phase: f32, light: bool) -> RgbaImage {
    let mut frame = RgbaImage::new(SIZE, SIZE);
    if texture.width() == 0 || texture.height() == 0 {
        return frame;
    }
    let phase = if phase.is_finite() { phase } else { 0.0 };
    let center = SIZE as f32 / 2.0;
    for top in (0..SIZE).step_by(CELL_HEIGHT as usize) {
        for left in (0..SIZE).step_by(CELL_WIDTH as usize) {
            let x = (left as f32 + 2.5 - center) / RADIUS;
            let y = (center - top as f32 - 3.5) / RADIUS;
            let Some((u, v, illumination)) = project(x, y, phase) else {
                continue;
            };
            let tx = ((u * texture.width() as f32) as u32).min(texture.width() - 1);
            let ty = ((v * texture.height() as f32) as u32).min(texture.height() - 1);
            let [red, green, blue] = texture.get_pixel(tx, ty).0;
            let luminance =
                (0.2126 * red as f32 + 0.7152 * green as f32 + 0.0722 * blue as f32) / 255.0;
            // Even deep oceans need a sparse glyph field for the continents to read.
            let density = (0.20 + 0.80 * luminance.sqrt()) * (0.78 + 0.22 * illumination);
            let glyph = GLYPHS[((density * 9.0).round() as usize).min(GLYPHS.len() - 1)];
            let shade = 0.76 + 0.24 * illumination;
            let channel = |base: f32, sample: u8, gain: f32| -> u8 {
                let ink = (base + sample as f32 * gain) * shade;
                (if light { ink * 0.56 } else { ink }).clamp(0.0, 255.0) as u8
            };
            let color = Rgba([
                channel(40.0, red, 0.69),
                channel(70.0, green, 0.67),
                channel(83.0, blue, 0.64),
                255,
            ]);
            for (dy, bits) in glyph.into_iter().enumerate() {
                for dx in 0..5 {
                    if bits & (1 << (4 - dx)) != 0 && left + dx < SIZE && top + (dy as u32) < SIZE {
                        frame.put_pixel(left + dx, top + dy as u32, color);
                    }
                }
            }
        }
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> RgbImage {
        decode_texture(include_bytes!("../assets/earth/earth.jpg")).unwrap()
    }

    #[test]
    fn snapshot_has_a_valid_bounded_world_map() {
        assert_eq!(snapshot().dimensions(), (1024, 512));
        assert!(decode_texture(&[]).is_err());
        assert!(decode_texture(b"not an image").is_err());
        assert!(decode_texture(&vec![0; MAX_TEXTURE_BYTES + 1]).is_err());
    }

    #[test]
    fn texture_aspect_ratio_is_validated() {
        let mut bytes = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(64, 64)
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        assert!(decode_texture(bytes.get_ref()).is_err());
    }

    #[test]
    fn projection_wraps_and_rejects_points_outside_the_globe() {
        assert!(project(1.01, 0.0, 0.0).is_none());
        assert!(project(0.0, -1.01, 0.0).is_none());
        assert_eq!(project(0.2, 0.3, 0.0), project(0.2, 0.3, 1.0));
        for (x, y) in [(0.0, 1.0), (0.0, -1.0), (1.0, 0.0), (-1.0, 0.0)] {
            let (u, v, _) = project(x, y, 0.0).unwrap();
            assert!((0.0..1.0).contains(&u));
            assert!((0.0..=1.0).contains(&v));
        }
    }

    #[test]
    fn frame_is_transparent_outside_a_round_globe_and_rotates() {
        let source = snapshot();
        let frame = render(&source, 0.0, false);
        assert_eq!(frame.dimensions(), (SIZE, SIZE));
        for (x, y) in [(0, 0), (SIZE - 1, 0), (0, SIZE - 1), (SIZE - 1, SIZE - 1)] {
            assert_eq!(frame.get_pixel(x, y).0[3], 0);
        }
        let occupied: Vec<_> = frame
            .enumerate_pixels()
            .filter(|(_, _, p)| p.0[3] != 0)
            .collect();
        assert!(occupied.len() > 10_000);
        let min_x = occupied.iter().map(|(x, _, _)| *x).min().unwrap();
        let max_x = occupied.iter().map(|(x, _, _)| *x).max().unwrap();
        let min_y = occupied.iter().map(|(_, y, _)| *y).min().unwrap();
        let max_y = occupied.iter().map(|(_, y, _)| *y).max().unwrap();
        assert!(((max_x - min_x) as i32 - (max_y - min_y) as i32).abs() <= 12);
        assert_ne!(frame, render(&source, 0.25, false));
        assert_eq!(frame, render(&source, 1.0, false));
    }

    #[test]
    fn light_appearance_has_darker_ink_with_the_same_geometry() {
        let source = snapshot();
        let dark = render(&source, 0.0, false);
        let light = render(&source, 0.0, true);
        let mut dark_sum = 0_u64;
        let mut light_sum = 0_u64;
        for (a, b) in dark.pixels().zip(light.pixels()) {
            assert_eq!(a.0[3], b.0[3]);
            dark_sum += a.0[..3].iter().map(|v| *v as u64).sum::<u64>();
            light_sum += b.0[..3].iter().map(|v| *v as u64).sum::<u64>();
        }
        assert!(light_sum * 2 < dark_sum * 3 / 2);
    }
}
