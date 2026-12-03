//! Screen-space overlay for ESP boxes, labels and glow outlines.
//!
//! CS2 draws with Vulkan and owns its UI, so there is no draw list to append
//! to from inside the process (the bundled ImGui is never rendered). The
//! renderer therefore opens its own full-screen X11 window with a 32-bit ARGB
//! visual and an empty input shape: it sits above the game, is click-through,
//! and composites with per-pixel alpha.
//!
//! The thread only reads [`crate::overlay::current_draw_list`], produced by the
//! runtime tick on the game thread, and rasterizes it with the software
//! primitives in [`crate::ui::draw`]. All colors are premultiplied before they
//! reach the window, which is what X compositors expect from an ARGB32 visual.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::logging;
use crate::overlay::{current_draw_list, DrawCommand};
use crate::ui::font;
use crate::ui::x11::Window;

static STARTED: AtomicBool = AtomicBool::new(false);

/// Starts the overlay thread once. `VIBEKILL_NO_UI=1` disables it.
pub fn start() {
    if std::env::var_os("VIBEKILL_NO_UI").is_some() {
        return;
    }
    if STARTED.swap(true, Ordering::SeqCst) {
        return;
    }

    let spawned = std::thread::Builder::new()
        .name("vibekill-overlay".to_owned())
        .stack_size(1 << 20)
        .spawn(run);

    if let Err(error) = spawned {
        STARTED.store(false, Ordering::SeqCst);
        logging::error(format!("cannot start the overlay thread: {error}"));
    }
}

fn run() {
    let (width, height) = screen_size();
    let mut last_module_check = std::time::Instant::now();
    let Some(mut window) = open_overlay(width, height) else {
        logging::warn(
            "esp overlay: no 32-bit ARGB visual or libXext; screen drawing disabled",
        );
        return;
    };

    // Features project with the real screen resolution, not the config value.
    crate::ui::publish_screen_size(width as u32, height as u32);
    logging::info(format!("esp overlay ready at {width}x{height}"));

    // 32-bit TrueColor pixels are stored in the order their masks describe
    // (B,G,R,A on the usual little-endian ARGB visual), not as R,G,B,A.
    let channels = channel_offsets(window.pixel_masks());

    let mut pixels = vec![0u8; width * height * 4];
    let mut mapped = true;

    loop {
        // The game process is gone: stop drawing and drop the overlay window.
        if last_module_check.elapsed() >= std::time::Duration::from_secs(1) {
            last_module_check = std::time::Instant::now();
            let maps_ok = std::fs::read_to_string("/proc/self/maps")
                .map(|maps| {
                    maps.lines().any(|line| {
                        line.split_whitespace()
                            .last()
                            .map(|p| {
                                std::path::Path::new(p)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    == Some(crate::build::CLIENT_MODULE)
                            })
                            .unwrap_or(false)
                    })
                })
                .unwrap_or(true);
            if !maps_ok {
                return;
            }
        }
        let mut commands = current_draw_list()
            .map(|list| list.commands)
            .unwrap_or_default();

        // Render the runtime's debug HUD only when Panorama is not handling it.
        if !crate::ingame_ui::panorama_hud_available() {
            if let Ok(guard) = crate::overlay::DEBUG_TEXT.lock() {
                if !guard.is_empty() {
                    for (i, line) in guard.lines().enumerate() {
                        commands.push(DrawCommand::Text {
                            x: 10.0,
                            y: 10.0 + i as f32 * 16.0,
                            text: line.to_string(),
                            color: [255, 255, 255, 255],
                        });
                    }
                }
            }
        }

        if commands.is_empty() {
            if mapped {
                // Unmap so the transparent full-screen window stops covering the
                // desktop (and the GNOME top bar) while there is nothing to draw.
                window.set_visible(false);
                mapped = false;
            }
            std::thread::sleep(Duration::from_millis(16));
            continue;
        }

        if !mapped {
            window.set_visible(true);
            mapped = true;
        }
        pixels.fill(0);
        let mut canvas = Canvas {
            pixels: &mut pixels,
            width,
            height,
            channels,
        };
        for command in &commands {
            match command {
                DrawCommand::Rectangle {
                    x,
                    y,
                    width: box_width,
                    height: box_height,
                    color,
                    filled,
                    thickness,
                } => {
                    if *filled {
                        canvas.fill_rect(*x, *y, *box_width, *box_height, *color);
                    } else {
                        canvas.stroke_rect(*x, *y, *box_width, *box_height, *color, *thickness);
                    }
                }
                DrawCommand::Text { x, y, text, color } => {
                    canvas.text(*x, *y, text, *color);
                }
                DrawCommand::Triangle {
                    x,
                    y,
                    width: arrow_width,
                    height: arrow_height,
                    color,
                } => canvas.fill_triangle(*x, *y, *arrow_width, *arrow_height, *color),
                DrawCommand::Circle {
                    x,
                    y,
                    radius,
                    color,
                    thickness,
                    filled,
                } => {
                    if *filled {
                        canvas.fill_circle(*x, *y, *radius, *color);
                    } else {
                        canvas.stroke_circle(*x, *y, *radius, *color, *thickness);
                    }
                }
            }
        }

        window.present(&mut pixels);
        window.raise();
        std::thread::sleep(Duration::from_millis(16));
    }
}

/// Byte offset of the red, green and blue channel inside one pixel.
fn channel_offsets(masks: [u32; 3]) -> [usize; 3] {
    let offset = |mask: u32| mask.trailing_zeros() as usize / 8;
    let offsets = [offset(masks[0]), offset(masks[1]), offset(masks[2])];
    // A visual with missing or overlapping masks would make every channel
    // write the same byte; fall back to the standard BGR layout then.
    let valid = masks.iter().all(|mask| *mask != 0)
        && offsets.iter().all(|offset| *offset < 3)
        && offsets[0] != offsets[1]
        && offsets[1] != offsets[2]
        && offsets[0] != offsets[2];
    if valid {
        offsets
    } else {
        [2, 1, 0]
    }
}

fn screen_size() -> (usize, usize) {
    // The window module reports the X screen size through the display; ask it
    // by opening the overlay at the root window size.
    crate::ui::x11::screen_size().unwrap_or((1920, 1080))
}

fn open_overlay(width: usize, height: usize) -> Option<Window> {
    for attempt in 0..30 {
        if let Some(window) = Window::open_overlay(width, height) {
            return Some(window);
        }
        if attempt == 0 {
            logging::warn("esp overlay: X11 display not available yet; retrying");
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_offsets_follow_the_pixel_masks() {
        // Standard little-endian ARGB visual: bytes are B, G, R, A.
        assert_eq!(
            channel_offsets([0x00ff_0000, 0x0000_ff00, 0x0000_00ff]),
            [2, 1, 0]
        );
        assert_eq!(
            channel_offsets([0x0000_00ff, 0x0000_ff00, 0x00ff_0000]),
            [0, 1, 2]
        );
        // Missing masks keep the standard layout instead of writing one byte.
        assert_eq!(channel_offsets([0, 0, 0]), [2, 1, 0]);
    }
}

/// Premultiplied ARGB pixel buffer with the three primitives the overlay needs.
struct Canvas<'a> {
    pixels: &'a mut [u8],
    width: usize,
    height: usize,
    /// Byte offset of R, G, B in a pixel; alpha is the remaining byte.
    channels: [usize; 3],
}

impl Canvas<'_> {
    fn fill_rect(&mut self, x: f32, y: f32, width: f32, height: f32, color: [u8; 4]) {
        let x0 = x.floor().max(0.0) as i32;
        let y0 = y.floor().max(0.0) as i32;
        let x1 = (x + width).ceil().min(self.width as f32) as i32;
        let y1 = (y + height).ceil().min(self.height as f32) as i32;

        for row in y0..y1 {
            for column in x0..x1 {
                self.blend(column, row, color);
            }
        }
    }

    fn stroke_rect(
        &mut self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [u8; 4],
        thickness: f32,
    ) {
        let t = thickness.max(1.0);
        let (x, y, width, height) = (x.floor(), y.floor(), width.ceil(), height.ceil());
        if width < 1.0 || height < 1.0 {
            return;
        }
        self.fill_rect(x, y, width, t, color);
        self.fill_rect(x, y + height - t, width, t, color);
        self.fill_rect(x, y, t, height, color);
        self.fill_rect(x + width - t, y, t, height, color);
    }

    /// Fills a triangle whose apex points down.
    fn fill_triangle(&mut self, x: f32, y: f32, width: f32, height: f32, color: [u8; 4]) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let rows = height.ceil() as i32;
        let top = y.floor() as i32;
        let center = x + width * 0.5;
        for row in 0..rows {
            let progress = (row as f32 + 0.5) / rows as f32;
            let half = width * 0.5 * (1.0 - progress);
            let start = (center - half).floor() as i32;
            let end = (center + half).ceil() as i32;
            for column in start..end {
                self.blend(column, top + row, color);
            }
        }
    }

    fn text(&mut self, x: f32, y: f32, text: &str, color: [u8; 4]) {
        let mut cursor = x.round() as i32;
        let top = y.round() as i32;

        for character in text.chars() {
            let index = font::glyph_index(character)
                .or_else(|| font::glyph_index('?'))
                .unwrap_or(0);
            let glyph = &font::GLYPHS[index * font::GLYPH_BYTES..(index + 1) * font::GLYPH_BYTES];

            for row in 0..font::GLYPH_H {
                for column in 0..font::GLYPH_W {
                    let coverage = glyph[row * font::GLYPH_W + column];
                    if coverage == 0 {
                        continue;
                    }
                    let alpha = (color[3] as u32 * coverage as u32) / 255;
                    if alpha == 0 {
                        continue;
                    }
                    self.blend(
                        cursor + column as i32,
                        top + row as i32,
                        [color[0], color[1], color[2], alpha as u8],
                    );
                }
            }
            cursor += font::ADVANCE as i32;
        }
    }

    /// Fills a circle centered at `(cx, cy)`.
    fn fill_circle(&mut self, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
        if radius <= 0.0 {
            return;
        }
        let r = radius.ceil() as i32;
        let cx = cx.round() as i32;
        let cy = cy.round() as i32;
        for dy in -r..=r {
            let half = (radius * radius - dy as f32 * dy as f32).sqrt();
            let x0 = (cx as f32 - half).floor() as i32;
            let x1 = (cx as f32 + half).ceil() as i32;
            for x in x0..=x1 {
                self.blend(x, cy + dy, color);
            }
        }
    }

    /// Strokes a circle outline centered at `(cx, cy)`.
    fn stroke_circle(&mut self, cx: f32, cy: f32, radius: f32, color: [u8; 4], thickness: f32) {
        if radius <= 0.0 {
            return;
        }
        let t = thickness.max(1.0);
        let outer = radius + t * 0.5;
        let inner = (radius - t * 0.5).max(0.0);
        let r = outer.ceil() as i32;
        let cx = cx.round() as i32;
        let cy = cy.round() as i32;
        for dy in -r..=r {
            for dx in -r..=r {
                let d = ((dx * dx + dy * dy) as f32).sqrt();
                if d >= inner && d <= outer {
                    self.blend(cx + dx, cy + dy, color);
                }
            }
        }
    }

    /// Writes a premultiplied pixel over the transparent background.
    fn blend(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let alpha = color[3] as u32;
        if alpha == 0 {
            return;
        }
        let offset = (y as usize * self.width + x as usize) * 4;
        let target = &mut self.pixels[offset..offset + 4];
        let existing = target[3] as u32;
        let combined = alpha + existing * (255 - alpha) / 255;
        if combined == 0 {
            return;
        }
        let current = [
            target[self.channels[0]] as u32,
            target[self.channels[1]] as u32,
            target[self.channels[2]] as u32,
        ];
        let premultiplied = [
            (color[0] as u32 * alpha) / 255,
            (color[1] as u32 * alpha) / 255,
            (color[2] as u32 * alpha) / 255,
        ];
        for channel in 0..3 {
            let value =
                premultiplied[channel] + current[channel] * (255 - alpha) / 255;
            target[self.channels[channel]] = value.min(255) as u8;
        }
        target[3] = combined.min(255) as u8;
    }
}
