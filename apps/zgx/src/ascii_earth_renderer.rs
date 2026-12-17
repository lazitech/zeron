//! A bounded, CPU-rendered ASCII projection of an equirectangular Earth map.
//!
//! Rendering produces ordinary RGBA pixels for the zgx host image.

use image::{RgbImage, Rgba, RgbaImage};
use std::f32::consts::{PI, TAU};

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

/// Decode a bounded 2:1 world map using zgx's image decoder.
pub(crate) fn decode_texture(bytes: &[u8]) -> Result<RgbImage, String> {
    if bytes.is_empty() || bytes.len() > MAX_TEXTURE_BYTES {
        return Err("invalid texture size".into());
    }
    // Cloud maps are JPEG. Read SOF before decoding to bound allocations.
    let dims = jpeg_dimensions(bytes).ok_or("invalid JPEG dimensions")?;
    if dims != (1024, 512) {
        return Err("invalid texture dimensions".into());
    }
    let decoded = zgx_gpu::assets::decode_image(bytes).map_err(|e| e.to_string())?;
    if (decoded.width(), decoded.height()) != dims {
        return Err("decoded texture dimensions changed".into());
    }
    let mut rgb = Vec::with_capacity((dims.0 * dims.1 * 3) as usize);
    for p in decoded.pixels().chunks_exact(4) {
        rgb.extend_from_slice(&p[..3]);
    }
    RgbImage::from_raw(dims.0, dims.1, rgb).ok_or_else(|| "invalid pixel data".into())
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.get(..2)? != [0xff, 0xd8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xff {
            return None;
        }
        while bytes.get(i) == Some(&0xff) {
            i += 1;
        }
        let marker = *bytes.get(i)?;
        i += 1;
        if marker == 0xd9 || marker == 0xda {
            return None;
        }
        if marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let len = u16::from_be_bytes([*bytes.get(i)?, *bytes.get(i + 1)?]) as usize;
        if len < 2 || i.checked_add(len)? > bytes.len() {
            return None;
        }
        if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
            if len < 7 {
                return None;
            }
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            return Some((w, h));
        }
        i += len;
    }
    None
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
#[path = "ascii_earth_render_reference.rs"]
mod previous;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn light_ink_keeps_geometry_and_invalid_textures_are_rejected() {
        assert!(decode_texture(&[]).is_err());
        assert!(decode_texture(b"not a JPEG").is_err());
        assert!(decode_texture(&vec![0; MAX_TEXTURE_BYTES + 1]).is_err());
        let texture = decode_texture(include_bytes!("../assets/earth/earth.jpg")).unwrap();
        let dark = render(&texture, 0.0, false);
        let light = render(&texture, 0.0, true);
        let (mut dark_sum, mut light_sum) = (0u64, 0u64);
        for (a, b) in dark.pixels().zip(light.pixels()) {
            assert_eq!(a[3], b[3]);
            dark_sum += a.0[..3].iter().map(|v| u64::from(*v)).sum::<u64>();
            light_sum += b.0[..3].iter().map(|v| u64::from(*v)).sum::<u64>();
        }
        assert!(light_sum * 2 < dark_sum * 3 / 2);
        assert_eq!(dark.get_pixel(0, 0)[3], 0);
    }
    #[test]
    fn fixed_rotation_small_grid_snapshot() {
        let texture = RgbImage::from_pixel(64, 32, image::Rgb([80, 120, 160]));
        let frame = render(&texture, 0.25, false);
        let rows: Vec<String> = (306..315)
            .map(|y| {
                (306..318)
                    .map(|x| {
                        if frame.get_pixel(x, y).0[3] == 0 {
                            '.'
                        } else {
                            '#'
                        }
                    })
                    .collect()
            })
            .collect();
        assert_eq!(
            rows,
            [
                "............",
                "#.#.#.#.#.#.",
                ".###...###..",
                "#####.#####.",
                ".###...###..",
                "#.#.#.#.#.#.",
                "............",
                "............",
                "............"
            ]
        );
    }
    #[test]
    fn report_render_frame_cost() {
        let texture = decode_texture(include_bytes!("../assets/earth/earth.jpg")).unwrap();
        // Compare both paths in the same binary/profile, interleaved to reduce
        // CPU-load bias. GPUI required the additional channel conversion.
        let (mut current, mut old) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        for i in 0..30 {
            let phase = i as f32 / 1200.0;
            let started = std::time::Instant::now();
            let frame = render(&texture, phase, false);
            current += started.elapsed();
            let started = std::time::Instant::now();
            let mut reference = previous::render(&texture, phase, false);
            let raster_time = started.elapsed();
            assert_eq!(frame, reference);
            let started = std::time::Instant::now();
            for pixel in reference.pixels_mut() {
                pixel.0.swap(0, 2);
            }
            std::hint::black_box(reference);
            old += raster_time + started.elapsed();
        }
        eprintln!(
            "ASCII Earth 640x640, 30 frames: zgx {:.3} ms/frame; GPUI reference + BGRA {:.3} ms/frame",
            current.as_secs_f64() * 1000.0 / 30.0,
            old.as_secs_f64() * 1000.0 / 30.0
        );
    }
    #[test]
    fn bundled_image_and_rotation() {
        let texture = decode_texture(include_bytes!("../assets/earth/earth.jpg")).unwrap();
        assert_eq!(texture.dimensions(), (1024, 512));
        assert_ne!(render(&texture, 0.0, false), render(&texture, 0.25, false));
        assert_eq!(render(&texture, 0.0, false), render(&texture, 1.0, false));
    }
}
