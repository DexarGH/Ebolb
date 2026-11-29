//! Rendering seam.
//!
//! The original project drew everything with Panorama panels inside the game
//! UI. That code is gone. Features publish a [`Frame`], a [`Renderer`] turns it
//! into draw commands, and a graphics backend displays them.
//!
//! [`OverlayRenderer`] produces a backend-neutral [`DrawList`]. It is the
//! exact command set a Dear ImGui backend needs (rectangles and text); the
//! GPU-side backend is not implemented yet because CS2 uses Vulkan on Linux
//! and D3D11/Vulkan on Windows and needs a swap-chain hook plus its own
//! descriptor/render-pass setup. That work belongs in `overlay/`, behind the
//! [`Renderer`] trait, and must not leak into features.
//!
//! The runtime ticks from the game thread (`render_hook`) when the
//! `CViewRender::OnRenderStart` hook installs successfully, so ImGui draw
//! calls can safely be made from there later.

use crate::features::Frame;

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
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        color: [u8; 4],
    },
}

/// Commands for one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    pub commands: Vec<DrawCommand>,
}

/// Turns feature data into draw commands. A future ImGui backend consumes the
/// resulting [`DrawList`] (or replaces this type with one that calls ImGui
/// directly).
#[derive(Default)]
pub struct OverlayRenderer {
    pub draw_list: DrawList,
}

const BOX_COLOR: [u8; 4] = [255, 0, 0, 255];
const TIMER_COLOR: [u8; 4] = [255, 200, 0, 255];
const ALERT_COLOR: [u8; 4] = [255, 80, 80, 255];

impl Renderer for OverlayRenderer {
    fn render(&mut self, frame: &Frame) {
        self.draw_list.commands.clear();

        for player_box in &frame.player_boxes {
            let color = if player_box.team == 2 {
                [255, 190, 80, 255]
            } else {
                [150, 200, 250, 255]
            };

            self.draw_list.commands.push(DrawCommand::Rectangle {
                x: player_box.x,
                y: player_box.y,
                width: player_box.width,
                height: player_box.height,
                color: BOX_COLOR,
                filled: false,
            });
            self.draw_list.commands.push(DrawCommand::Text {
                x: player_box.x,
                y: player_box.y - 14.0,
                text: format!("{} hp", player_box.health),
                color,
            });
        }

        if let Some(timer) = &frame.bomb_timer {
            let mut text = format!("Bomb {:.1}s", timer.seconds_left);
            if let Some(defuse) = timer.defuse_seconds_left {
                text.push_str(&format!("  defuse {defuse:.1}s"));
            }
            self.draw_list.commands.push(DrawCommand::Text {
                x: 20.0,
                y: 20.0,
                text,
                color: TIMER_COLOR,
            });
        }

        if let Some(alert) = &frame.plant_alert {
            self.draw_list.commands.push(DrawCommand::Text {
                x: 20.0,
                y: 40.0,
                text: format!("Planting {:.1}s", alert.seconds_to_arming_end),
                color: ALERT_COLOR,
            });
        }

        // Model/outline glow are world effects, not screen-space commands;
        // their targets are applied through the game glow pipeline instead.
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
    fn player_box_becomes_outline_and_health_text() {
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

        assert_eq!(renderer.draw_list.commands.len(), 2);
        assert!(matches!(
            &renderer.draw_list.commands[0],
            DrawCommand::Rectangle {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 60.0,
                filled: false,
                ..
            }
        ));
        assert_eq!(
            renderer.draw_list.commands[1],
            DrawCommand::Text {
                x: 10.0,
                y: 6.0,
                text: "87 hp".to_owned(),
                color: [255, 190, 80, 255],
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
