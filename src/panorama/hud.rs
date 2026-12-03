//! Panorama HUD and ESP panels.
//!
//! The panels are created once under the game's HUD root. Every update is a
//! compact JavaScript program that writes the current frame into those fixed
//! panels. This keeps the native surface tiny (only `RunScript`) and avoids
//! re-creating panels while the game is running.

use crate::features::Frame;

/// One-shot script that creates the HUD root, the text labels and the ESP pool.
pub const CREATE_SCRIPT: &str = r##"(function(){
  var hud = $.GetContextPanel();
  var find = function(parent, name) {
    if (!parent) return null;
    var panel = parent.FindChildTraverse(name);
    if (!panel && parent.FindChildInLayoutFile) panel = parent.FindChildInLayoutFile(name);
    if (!panel) panel = $('#' + name);
    return panel;
  };
  var root = find(hud, 'VK_HUD_ROOT');
  if (root && find(root, 'VK_ESP')) {
    hud.SetAttributeString('vk_hud_ready', '1');
    return;
  }
  if (root) root.DeleteAsync(0);
  root = $.CreatePanel('Panel', hud, 'VK_HUD_ROOT', {
    hittest: false,
    style: 'width:100%; height:100%; position:0px 0px; flow-children:none; z-index:0;'
  });
  if (!root) {
    hud.SetAttributeString('vk_hud_ready', '0');
    return;
  }
  root.visible = false;

  var bomb = $.CreatePanel('Label', root, 'VK_BombTimer', {
    hittest: false,
    text: '',
    style: 'position:20px 20px; font-size:22px; font-weight:bold; color:#ffd25aff; background-color:#0a0a10c8; border:1px solid #ffd25a33; border-radius:6px; padding:6px 12px; text-shadow:0px 1px 3px 3 #000000ff; white-space:nowrap;'
  });
  bomb.visible = false;

  var plant = $.CreatePanel('Label', root, 'VK_PlantAlert', {
    hittest: false,
    text: '',
    style: 'position:20px 58px; font-size:20px; font-weight:bold; color:#ff6b6bff; background-color:#0a0a10c8; border:1px solid #ff6b6b33; border-radius:6px; padding:6px 12px; text-shadow:0px 1px 3px 3 #000000ff; white-space:nowrap;'
  });
  plant.visible = false;

  var debug = $.CreatePanel('Label', root, 'VK_Debug', {
    hittest: false,
    text: '',
    style: 'position:20px 96px; font-size:14px; color:#eeeeeeff; background-color:#0a0a10b0; border-radius:5px; padding:6px 10px; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap;'
  });
  debug.visible = false;

  var esp = $.CreatePanel('Panel', root, 'VK_ESP', {
    hittest: false,
    style: 'width:100%; height:100%; position:0px 0px; flow-children:none; z-index:0;'
  });
  if (!esp) {
    root.DeleteAsync(0);
    hud.SetAttributeString('vk_hud_ready', '0');
    return;
  }

  for (var i = 0; i < 32; ++i) {
    var row = $.CreatePanel('Panel', esp, 'vk_player_' + i, {
      hittest: false,
      style: 'width:0px; height:0px; position:50% 50%; flow-children:none;'
    });
    row.visible = false;
    var box = $.CreatePanel('Panel', row, '', {
      hittest: false,
      style: 'width:200px; height:80px; position:-100px 0px; flow-children:down;'
    });
    $.CreatePanel('Image', box, '', {
      src: 's2r://panorama/images/hud/reticle/playerid_arrow.vsvg',
      textureheight: '24',
      hittest: false,
      style: 'horizontal-align:center;'
    });
    $.CreatePanel('Label', box, '', {
      hittest: false,
      text: '100',
      style: 'font-size:24px; font-weight:black; font-family:Stratum2, notosans, "Arial Unicode MS"; horizontal-align:center; text-shadow:0px 1px 3px 3 #000000ff;'
    });
  }
  hud.SetAttributeString('vk_hud_ready', '1');
})();"##;

/// Builds a compact update program for one frame.
pub fn update_script(
    frame: &Frame,
    in_game: bool,
    screen_width: u32,
    screen_height: u32,
    debug_text: &str,
    debug_enabled: bool,
) -> String {
    let mut script = String::with_capacity(1024 + frame.player_boxes.len() * 96);
    script.push_str(
        "(function(){var hud=$.GetContextPanel();var find=function(p,n){if(!p)return null;var v=p.FindChildTraverse(n);if(!v&&p.FindChildInLayoutFile)v=p.FindChildInLayoutFile(n);if(!v)v=$('#'+n);return v;};var root=find(hud,'VK_HUD_ROOT');if(!root){hud.SetAttributeString('vk_hud_ready','0');return;}",
    );
    script.push_str(if in_game {
        "root.visible=true;"
    } else {
        "root.visible=false;return;"
    });

    if let Some(timer) = &frame.bomb_timer {
        let mut text = format!("Bomb {:.1}s", timer.seconds_left);
        if let Some(defuse) = timer.defuse_seconds_left {
            text.push_str(&format!("  defuse {defuse:.1}s"));
        }
        script.push_str("var b=root.FindChildTraverse('VK_BombTimer');b.visible=true;b.text=");
        script.push_str(&js_str(&text));
        script.push(';');
    } else {
        script.push_str("var b=root.FindChildTraverse('VK_BombTimer');if(b)b.visible=false;");
    }

    if let Some(alert) = &frame.plant_alert {
        script.push_str("var p=root.FindChildTraverse('VK_PlantAlert');p.visible=true;p.text=");
        script.push_str(&js_str(&format!(
            "Planting {:.1}s",
            alert.seconds_to_arming_end
        )));
        script.push(';');
    } else {
        script.push_str("var p=root.FindChildTraverse('VK_PlantAlert');if(p)p.visible=false;");
    }

    if debug_enabled && !debug_text.is_empty() {
        script.push_str("var d=root.FindChildTraverse('VK_Debug');d.visible=true;d.text=");
        script.push_str(&js_str(debug_text));
        script.push(';');
    } else {
        script.push_str("var d=root.FindChildTraverse('VK_Debug');if(d)d.visible=false;");
    }

    script.push_str("var esp=find(root,'VK_ESP');if(!esp){hud.SetAttributeString('vk_hud_ready','0');return;}var rows=esp.Children();var i;for(i=0;i<rows.length;++i)rows[i].visible=false;");

    let width = screen_width.max(1) as f32;
    let height = screen_height.max(1) as f32;
    let mut players = Vec::with_capacity(frame.player_boxes.len());
    for player in &frame.player_boxes {
        if player.width <= 0.0 || player.height <= 0.0 {
            continue;
        }
        let x = ((player.x + player.width * 0.5) / width * 100.0).clamp(-10.0, 110.0);
        let y = ((player.y + player.height) / height * 100.0).clamp(-10.0, 110.0);
        let arrow = team_color(player.team);
        let health = health_color(player.health);
        players.push(format!(
            "[{x:.3},{y:.3},'{}','{}','{}']",
            player.health.clamp(0, 100),
            color(arrow),
            color(health)
        ));
    }
    script.push_str("var p=[");
    script.push_str(&players.join(","));
    script.push_str("];for(i=0;i<p.length&&i<rows.length;++i){var r=rows[i];var v=p[i];r.visible=true;r.style.position=v[0].toFixed(2)+'% '+v[1].toFixed(2)+'%';var box=r.Children()[0];var a=box.Children()[0];var h=box.Children()[1];a.style.washColor=v[3];h.text=v[2];h.style.color=v[4];}");
    script.push_str("})();");
    script
}

fn team_color(team: u8) -> [u8; 4] {
    if team == 2 {
        [255, 178, 64, 255]
    } else {
        [120, 180, 255, 255]
    }
}

fn health_color(health: i32) -> [u8; 4] {
    let fraction = health.clamp(0, 100) as f32 / 100.0;
    [
        ((1.0 - fraction) * 255.0).round() as u8,
        (fraction * 255.0).round() as u8,
        0,
        255,
    ]
}

fn color(color: [u8; 4]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        color[0], color[1], color[2], color[3]
    )
}

fn js_str(value: &str) -> String {
    let mut output = String::with_capacity(value.len() + 2);
    output.push('\'');
    for character in value.chars() {
        match character {
            '\\' => output.push_str("\\\\"),
            '\'' => output.push_str("\\'"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            _ => output.push(character),
        }
    }
    output.push('\'');
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{BombTimerView, PlantAlertView, PlayerBox};

    #[test]
    fn empty_frame_hides_everything() {
        let script = update_script(&Frame::default(), true, 1920, 1080, "", false);
        assert!(script.contains("root.visible=true"));
        assert!(script.contains("FindChildTraverse('VK_BombTimer')"));
        assert!(script.contains("var p=[]"));
    }

    #[test]
    fn update_clears_the_ready_flag_when_the_root_is_gone() {
        let script = update_script(&Frame::default(), true, 1920, 1080, "", false);
        assert!(script.contains("hud.SetAttributeString('vk_hud_ready','0')"));
    }

    #[test]
    fn create_script_only_marks_ready_for_a_complete_root() {
        assert!(CREATE_SCRIPT.contains("FindChildInLayoutFile"));
        assert!(CREATE_SCRIPT.contains("hud.SetAttributeString('vk_hud_ready', '0')"));
        assert!(CREATE_SCRIPT.contains("hud.SetAttributeString('vk_hud_ready', '1')"));
    }

    #[test]
    fn update_contains_players_and_timer() {
        let frame = Frame {
            player_boxes: vec![PlayerBox {
                x: 100.0,
                y: 200.0,
                width: 40.0,
                height: 80.0,
                health: 42,
                team: 2,
                is_local: false,
            }],
            bomb_timer: Some(BombTimerView {
                seconds_left: 12.3,
                bombsite: 0,
                defusing: true,
                defuse_seconds_left: Some(4.5),
                can_be_defused: true,
            }),
            plant_alert: Some(PlantAlertView {
                seconds_to_arming_end: 2.1,
            }),
            ..Frame::default()
        };
        let script = update_script(&frame, true, 1920, 1080, "tick: 1", true);
        assert!(script.contains("Bomb 12.3s"));
        assert!(script.contains("Planting 2.1s"));
        assert!(script.contains("42"));
        assert!(script.contains("tick: 1"));
        assert!(script.contains("var p=[["));
    }
}
