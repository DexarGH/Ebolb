//! Rendering seam.
//!
//! The original project drew everything with Panorama panels inside the game
//! UI. That code is gone. Features publish a [`Frame`], a [`Renderer`] turns it
//! into draw commands, and a graphics backend displays them.
//!
//! [`OverlayRenderer`] produces a backend-neutral [`DrawList`]. CS2 renders with
//! Vulkan and Panorama owns the UI, so there is no draw list to append to; the
//! list is published and rasterized by the full-screen X11 overlay in
//! [`crate::overlay_window`]. The menu in [`crate::ingame_ui`] draws through the
//! same software rasterizer.
//!
//! The runtime ticks from the game thread (`render_hook`) when the
//! `CViewRender::OnRenderStart` hook installs successfully, which is where a
//! future in-game renderer (Vulkan present hook) would read feature data.

use std::sync::Mutex;

/// Global debug text published by the runtime. The overlay renders it as a
/// small HUD in the top-left corner.
pub static DEBUG_TEXT: Mutex<String> = Mutex::new(String::new());

use crate::features::Frame;
use crate::ui::font;

pub trait Renderer: Send {
    fn render(&mut self, frame: &Frame);
}

/// Renderer used until a graphics backend is installed.
pub struct NullRenderer;

impl Renderer for NullRenderer {
    fn render(&mut self, _frame: &Frame) {}
}

/// One backend-neutral draw command.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
    Rectangle {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [u8; 4],
        filled: bool,
        thickness: f32,
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        color: [u8; 4],
    },
    /// Filled triangle whose apex points down; `(x, y)` is the top-left corner
    /// of its bounding box. Used by the player position arrow.
    Triangle {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        color: [u8; 4],
    },
    /// Circle centered at `(x, y)`.
    Circle {
        x: f32,
        y: f32,
        radius: f32,
        color: [u8; 4],
        thickness: f32,
        filled: bool,
    },
}

/// Commands for one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    pub commands: Vec<DrawCommand>,
}

static LATEST_DRAW_LIST: Mutex<DrawList> = Mutex::new(DrawList {
    commands: Vec::new(),
});

pub fn publish_draw_list(draw_list: &DrawList) {
    if let Ok(mut guard) = LATEST_DRAW_LIST.lock() {
        *guard = draw_list.clone();
    }
}

pub fn current_draw_list() -> Option<DrawList> {
    LATEST_DRAW_LIST.lock().ok().map(|guard| guard.clone())
}

/// Turns feature data into draw commands. A future ImGui backend consumes the
/// resulting [`DrawList`] (or replaces this type with one that calls ImGui
/// directly).
#[derive(Default)]
pub struct OverlayRenderer {
    pub draw_list: DrawList,
}

/// Team 2 (T) is orange, team 3 (CT) is blue, like the upstream
/// default colours.
fn team_color(team: u8) -> [u8; 4] {
    if team == 2 {
        [255, 178, 64, 255]
    } else {
        [120, 180, 255, 255]
    }
}

/// Health bar colour: red at 1 HP, green at 100 HP.
fn health_color(health: i32) -> [u8; 4] {
    let fraction = health.clamp(0, 100) as f32 / 100.0;
    [
        ((1.0 - fraction) * 255.0).round() as u8,
        (fraction * 255.0).round() as u8,
        0,
        255,
    ]
}

const SHADOW: [u8; 4] = [0, 0, 0, 220];

/// Size of the position arrow drawn under the player's feet.
const ARROW_WIDTH: f32 = 12.0;
const ARROW_HEIGHT: f32 = 7.0;
/// Space between the arrow and the health number.
const TEXT_GAP: f32 = 4.0;
const TIMER_COLOR: [u8; 4] = [255, 200, 0, 255];
const ALERT_COLOR: [u8; 4] = [255, 80, 80, 255];

impl Renderer for OverlayRenderer {
    fn render(&mut self, frame: &Frame) {
        self.draw_list.commands.clear();
        let mut commands = Vec::new();

        // Panorama owns the in-game HUD/ESP when it is available. Keep the X11
        // overlay as a fallback for the windowed/no-Panorama case.
        if !crate::ingame_ui::panorama_hud_available() {
            // Player info in world, the way the upstream cheat draws it: a small arrow under
            // the model that marks the player, with the health number below it.
            // There is no box and no health bar — upstream anchors a panel at the
            // player's feet (position arrow, health, weapon) instead.
            for player_box in &frame.player_boxes {
                let center_x = (player_box.x + player_box.width * 0.5).round();
                let feet_y = (player_box.y + player_box.height).round();

                commands.push(DrawCommand::Triangle {
                    x: center_x - ARROW_WIDTH * 0.5 + 1.0,
                    y: feet_y + 1.0,
                    width: ARROW_WIDTH,
                    height: ARROW_HEIGHT,
                    color: SHADOW,
                });
                commands.push(DrawCommand::Triangle {
                    x: center_x - ARROW_WIDTH * 0.5,
                    y: feet_y,
                    width: ARROW_WIDTH,
                    height: ARROW_HEIGHT,
                    color: team_color(player_box.team),
                });

                let health = player_box.health.clamp(0, 100).to_string();
                let text_x = center_x - (health.chars().count() * font::ADVANCE) as f32 / 2.0;
                let text_y = feet_y + ARROW_HEIGHT + TEXT_GAP;
                commands.push(DrawCommand::Text {
                    x: text_x + 1.0,
                    y: text_y + 1.0,
                    text: health.clone(),
                    color: SHADOW,
                });
                commands.push(DrawCommand::Text {
                    x: text_x,
                    y: text_y,
                    text: health,
                    color: health_color(player_box.health),
                });
            }

            if let Some(timer) = &frame.bomb_timer {
                let mut text = format!("Bomb {:.1}s", timer.seconds_left);
                if let Some(defuse) = timer.defuse_seconds_left {
                    text.push_str(&format!("  defuse {defuse:.1}s"));
                }
                commands.push(DrawCommand::Text {
                    x: 20.0,
                    y: 20.0,
                    text,
                    color: TIMER_COLOR,
                });
            }

            if let Some(alert) = &frame.plant_alert {
                commands.push(DrawCommand::Text {
                    x: 20.0,
                    y: 40.0,
                    text: format!("Planting {:.1}s", alert.seconds_to_arming_end),
                    color: ALERT_COLOR,
                });
            }
        }

        if let Some(circle) = &frame.fov_circle {
            commands.push(DrawCommand::Circle {
                x: circle.x,
                y: circle.y,
                radius: circle.radius,
                color: [255, 255, 255, 180],
                thickness: 2.0,
                filled: false,
            });
        }

        self.draw_list.commands = commands;
        publish_draw_list(&self.draw_list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{BombTimerView, Frame, PlantAlertView, PlayerBox};

    #[test]
    fn empty_frame_produces_no_commands() {
        let mut renderer = OverlayRenderer::default();
        renderer.render(&Frame::default());
        assert!(renderer.draw_list.commands.is_empty());
    }

    #[test]
    fn player_box_draws_position_arrow_and_health_text() {
        let frame = Frame {
            player_boxes: vec![PlayerBox {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 60.0,
                health: 87,
                team: 2,
                is_local: false,
            }],
            ..Frame::default()
        };

        let mut renderer = OverlayRenderer::default();
        renderer.render(&frame);

        // Arrow shadow, arrow, health shadow, health text — no box, no bar.
        assert_eq!(renderer.draw_list.commands.len(), 4);
        assert_eq!(
            renderer.draw_list.commands[0],
            DrawCommand::Triangle {
                x: 20.0,
                y: 81.0,
                width: 12.0,
                height: 7.0,
                color: SHADOW,
            }
        );
        assert_eq!(
            renderer.draw_list.commands[1],
            DrawCommand::Triangle {
                x: 19.0,
                y: 80.0,
                width: 12.0,
                height: 7.0,
                color: [255, 178, 64, 255],
            }
        );
        // Centred under the feet: 2 glyphs * 8px advance.
        assert_eq!(
            renderer.draw_list.commands[3],
            DrawCommand::Text {
                x: 17.0,
                y: 91.0,
                text: "87".to_owned(),
                color: health_color(87),
            }
        );
    }

    #[test]
    fn timer_and_alert_become_text() {
        let frame = Frame {
            bomb_timer: Some(BombTimerView {
                seconds_left: 35.0,
                bombsite: 0,
                defusing: true,
                defuse_seconds_left: Some(10.0),
                can_be_defused: true,
            }),
            plant_alert: Some(PlantAlertView {
                seconds_to_arming_end: 2.5,
            }),
            ..Frame::default()
        };

        let mut renderer = OverlayRenderer::default();
        renderer.render(&frame);

        assert_eq!(renderer.draw_list.commands.len(), 2);
        assert_eq!(
            renderer.draw_list.commands[0],
            DrawCommand::Text {
                x: 20.0,
                y: 20.0,
                text: "Bomb 35.0s  defuse 10.0s".to_owned(),
                color: TIMER_COLOR,
            }
        );
        assert_eq!(
            renderer.draw_list.commands[1],
            DrawCommand::Text {
                x: 20.0,
                y: 40.0,
                text: "Planting 2.5s".to_owned(),
                color: ALERT_COLOR,
            }
        );
    }
}
