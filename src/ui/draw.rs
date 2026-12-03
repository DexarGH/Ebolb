//! Small software rasterizer for the overlay.
//!
//! Keeping drawing in a pixel buffer avoids any dependency on a GUI toolkit
//! or on Dear ImGui's C++ backend. The visual language is intentionally plain:
//! flat colours, 1px borders, 6px corners, one accent.

use super::font::{self, GLYPH_BYTES, GLYPH_H, GLYPH_W};

pub type Color = [u8; 3];

pub const WINDOW_BG: Color = [13, 21, 29];
pub const SURFACE: Color = [20, 32, 43];
pub const SURFACE_HOVER: Color = [30, 45, 61];
pub const SURFACE_ACTIVE: Color = [13, 53, 74];
pub const BORDER: Color = [68, 68, 68];
pub const TEXT: Color = [204, 204, 204];
pub const MUTED: Color = [139, 148, 158];
pub const ACCENT: Color = [130, 216, 255];
pub const TITLE_BG: Color = [16, 25, 34];
pub const SUCCESS: Color = [128, 164, 56];

/// Mixes two colours; `t == 0.0` returns `a`, `t == 1.0` returns `b`.
pub fn lerp(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * t).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * t).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * t).round() as u8,
    ]
}

/// Ease-out curve used by the menu transitions.
pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

/// Drawing primitives shared by the software canvas and the in-game ImGui
/// backend. Coordinates are logical pixels relative to the menu origin.
pub trait Surface {
    fn clear(&mut self, color: Color);
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, fill: Color, border: Color);
    fn rect_filled(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color);
    fn line(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color);
    fn text(&mut self, x: i32, y: i32, text: &str, color: Color);
    fn text_muted(&mut self, x: i32, y: i32, text: &str);
    /// Draws `text`, shortening it with `..` so it never leaves `max_w`.
    fn text_fit(&mut self, x: i32, y: i32, max_w: i32, text: &str, color: Color);
}

pub struct Canvas<'a> {
    pub pixels: &'a mut [u8],
    pub width: usize,
    pub height: usize,
    /// Offset of the drawn area inside the buffer. Used when the window is
    /// larger than the drawn menu (the menu window is screen-sized while only
    /// the menu rectangle is drawn).
    origin: (i32, i32),
    /// Size of the drawn area.
    logical: (i32, i32),
    masks: [u32; 3],
}

impl<'a> Canvas<'a> {
    pub fn new(pixels: &'a mut [u8], width: usize, height: usize, masks: [u32; 3]) -> Self {
        assert_eq!(pixels.len(), width * height * 4);
        Self {
            pixels,
            width,
            height,
            origin: (0, 0),
            logical: (width as i32, height as i32),
            masks,
        }
    }

    /// Draws into `width` x `height` at `(x, y)`, leaving the rest of the
    /// buffer untouched.
    pub fn with_origin(mut self, x: i32, y: i32, width: usize, height: usize) -> Self {
        self.origin = (x, y);
        self.logical = (width as i32, height as i32);
        self
    }

    pub fn clear(&mut self, color: Color) {
        let pixel = self.pack(color[0], color[1], color[2]);
        let (left, top) = self.origin;
        let x0 = left.max(0);
        let y0 = top.max(0);
        let x1 = (left + self.logical.0).min(self.width as i32);
        let y1 = (top + self.logical.1).min(self.height as i32);
        for row in y0..y1 {
            let begin = (row as usize * self.width + x0 as usize) * 4;
            let finish = (row as usize * self.width + x1 as usize) * 4;
            if begin >= finish {
                continue;
            }
            for chunk in self.pixels[begin..finish].chunks_exact_mut(4) {
                chunk.copy_from_slice(&pixel);
            }
        }
    }

    pub fn rect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        fill: Color,
        border: Color,
    ) {
        self.rect_filled(x, y, w, h, radius, border);
        self.rect_filled(x + 1, y + 1, w - 2, h - 2, (radius - 1).max(0), fill);
    }

    pub fn rect_filled(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
        if w <= 0 || h <= 0 {
            return;
        }
        let x = x + self.origin.0;
        let y = y + self.origin.1;
        let radius = radius.clamp(0, w.min(h) / 2);
        let pixel = self.pack(color[0], color[1], color[2]);
        let x0 = x.max(self.origin.0);
        let y0 = y.max(self.origin.1);
        let x1 = (x + w).min(self.origin.0 + self.logical.0);
        let y1 = (y + h).min(self.origin.1 + self.logical.1);

        for row in y0..y1 {
            let mut inset = 0i32;
            if radius > 0 {
                let from_top = row - y;
                let from_bottom = y + h - 1 - row;
                let edge = from_top.min(from_bottom);
                if edge < radius {
                    let offset = (radius - edge) as f32;
                    let inside = (radius as f32 * radius as f32 - offset * offset)
                        .max(0.0)
                        .sqrt();
                    inset = (radius as f32 - inside).ceil() as i32;
                }
            }
            let start = x0.max(x + inset);
            let end = x1.min(x + w - inset);
            if start >= end {
                continue;
            }
            let begin = (row as usize * self.width + start as usize) * 4;
            let finish = (row as usize * self.width + end as usize) * 4;
            for chunk in self.pixels[begin..finish].chunks_exact_mut(4) {
                chunk.copy_from_slice(&pixel);
            }
        }
    }

    pub fn line(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        self.rect_filled(x, y, w, h, 0, color);
    }

    pub fn text(&mut self, x: i32, y: i32, text: &str, color: Color) {
        let x = x + self.origin.0;
        let y = y + self.origin.1;
        let mut cursor = x;
        for ch in text.chars() {
            let index = font::glyph_index(ch).unwrap_or_else(|| font::glyph_index('?').unwrap());
            let glyph = &font::GLYPHS[index * GLYPH_BYTES..(index + 1) * GLYPH_BYTES];
            for row in 0..GLYPH_H {
                let py = y + row as i32;
                if py < self.origin.1
                    || py >= self.origin.1 + self.logical.1
                    || py < 0
                    || py >= self.height as i32
                {
                    continue;
                }
                for col in 0..GLYPH_W {
                    let coverage = glyph[row * GLYPH_W + col];
                    if coverage == 0 {
                        continue;
                    }
                    let px = cursor + col as i32;
                    if px < self.origin.0
                        || px >= self.origin.0 + self.logical.0
                        || px < 0
                        || px >= self.width as i32
                    {
                        continue;
                    }
                    let offset = (py as usize * self.width + px as usize) * 4;
                    self.blend(offset, color, coverage);
                }
            }
            cursor += font::ADVANCE as i32;
        }
    }

    pub fn text_muted(&mut self, x: i32, y: i32, text: &str) {
        self.text(x, y, text, MUTED);
    }

    /// Draws `text` and truncates it with `..` when it is wider than `max_w`.
    pub fn text_fit(&mut self, x: i32, y: i32, max_w: i32, text: &str, color: Color) {
        let max_chars = max_w.max(0) as usize / font::ADVANCE;
        if font::text_width(text) <= max_w.max(0) as usize {
            self.text(x, y, text, color);
            return;
        }
        if max_chars < 3 {
            return;
        }
        let mut fitted: String = text.chars().take(max_chars - 2).collect();
        fitted.push_str("..");
        self.text(x, y, &fitted, color);
    }

    pub fn text_width(text: &str) -> usize {
        font::text_width(text)
    }

    fn blend(&mut self, offset: usize, color: Color, coverage: u8) {
        if coverage == 255 {
            let packed = self.pack(color[0], color[1], color[2]);
            self.pixels[offset..offset + 4].copy_from_slice(&packed);
            return;
        }

        let mut bytes = [0u8; 4];
        bytes.copy_from_slice(&self.pixels[offset..offset + 4]);
        let background = self.unpack(&bytes);
        let alpha = coverage as u32;
        let inverse = 255 - alpha;
        let blended = [
            ((background[0] * inverse + color[0] as u32 * alpha) / 255) as u8,
            ((background[1] * inverse + color[1] as u32 * alpha) / 255) as u8,
            ((background[2] * inverse + color[2] as u32 * alpha) / 255) as u8,
        ];
        let packed = self.pack(blended[0], blended[1], blended[2]);
        self.pixels[offset..offset + 4].copy_from_slice(&packed);
    }

    fn pack(&self, r: u8, g: u8, b: u8) -> [u8; 4] {
        let mut value = 0u32;
        for (mask, channel) in self.masks.iter().zip([r, g, b]) {
            let mask = *mask;
            if mask == 0 {
                continue;
            }
            let shift = mask.trailing_zeros();
            let range = mask >> shift;
            value |= ((channel as u32 * range) / 255) << shift;
        }
        value.to_ne_bytes()
    }

    fn unpack(&self, bytes: &[u8]) -> [u32; 3] {
        let value = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        let mut channels = [0u32; 3];
        for (mask, channel) in self.masks.iter().zip(channels.iter_mut()) {
            let shift = mask.trailing_zeros();
            *channel = ((value & *mask) >> shift) * 255 / (*mask >> shift);
        }
        channels
    }
}

impl Surface for Canvas<'_> {
    fn clear(&mut self, color: Color) {
        Canvas::clear(self, color);
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, fill: Color, border: Color) {
        Canvas::rect(self, x, y, w, h, radius, fill, border);
    }

    fn rect_filled(&mut self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: Color) {
        Canvas::rect_filled(self, x, y, w, h, radius, color);
    }

    fn line(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        Canvas::line(self, x, y, w, h, color);
    }

    fn text(&mut self, x: i32, y: i32, text: &str, color: Color) {
        Canvas::text(self, x, y, text, color);
    }

    fn text_muted(&mut self, x: i32, y: i32, text: &str) {
        Canvas::text_muted(self, x, y, text);
    }

    fn text_fit(&mut self, x: i32, y: i32, max_w: i32, text: &str, color: Color) {
        Canvas::text_fit(self, x, y, max_w, text, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canvas() -> Canvas<'static> {
        let pixels = vec![0u8; 8 * 8 * 4];
        let leaked: &'static mut [u8] = Box::leak(pixels.into_boxed_slice());
        Canvas::new(leaked, 8, 8, [0x00ff_0000, 0x0000_ff00, 0x0000_00ff])
    }

    #[test]
    fn rect_is_clipped_to_the_canvas() {
        let mut canvas = canvas();
        canvas.rect(-2, -2, 5, 5, 1, ACCENT, BORDER);
        assert_ne!(canvas.pixels[0..4], [0, 0, 0, 0]);
    }

    #[test]
    fn text_uses_the_embedded_font() {
        let mut canvas = canvas();
        canvas.text(0, 0, "A", TEXT);
        assert!(canvas.pixels.iter().any(|byte| *byte != 0));
    }

    #[test]
    fn text_width_tracks_advance() {
        assert_eq!(Canvas::text_width("abc"), font::ADVANCE * 3);
    }

    #[test]
    fn text_fit_keeps_long_text_inside_its_box() {
        let mut pixels = [0u8; 160 * 24 * 4];
        let mut canvas = Canvas::new(&mut pixels, 160, 24, [0xff0000, 0xff00, 0xff]);
        canvas.text_fit(0, 0, 80, "abcdefghijklmnopqrstuvwxyz", TEXT);
        // Only the first 8 columns of the canvas may contain pixels.
        let mut rightmost = 0usize;
        for row in 0..24 {
            for col in 0..160 {
                let offset = (row * 160 + col) * 4;
                if canvas.pixels[offset..offset + 4] != [0, 0, 0, 0] {
                    rightmost = rightmost.max(col);
                }
            }
        }
        assert!(rightmost < 80, "text leaked to column {rightmost}");
    }

    #[test]
    fn lerp_mixes_colours() {
        assert_eq!(lerp([0, 0, 0], [10, 20, 30], 0.0), [0, 0, 0]);
        assert_eq!(lerp([0, 0, 0], [10, 20, 30], 1.0), [10, 20, 30]);
        assert_eq!(lerp([0, 0, 0], [10, 20, 30], 0.5), [5, 10, 15]);
    }
}
