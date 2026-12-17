// Frozen raster from personal-gpui-ui-final (GPUI), for frame-cost comparison.
// Constants, glyphs and projection are the unchanged parent module definitions.
use super::*;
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
