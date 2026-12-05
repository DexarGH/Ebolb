//! Panorama HUD panels.
//!
//! The panels are created once under the game's HUD layout root. Every update is
//! a compact JavaScript program that writes the current frame into those fixed
//! panels. This keeps the native surface tiny (only `RunScript`) and avoids
//! re-creating panels while the game is running.

use crate::features::Frame;

/// One-shot script that creates the HUD root and its fixed panels.
pub const CREATE_SCRIPT: &str = r##"(function(){
  var hud = $.GetContextPanel();
  var host = hud;
  if (hud.id === 'Hud' && hud.GetParent && hud.GetParent()) {
    host = hud.GetParent();
  }
  var find = function(parent, name) {
    if (!parent) return null;
    var panel = parent.FindChildTraverse(name);
    if (!panel && parent.FindChildInLayoutFile) panel = parent.FindChildInLayoutFile(name);
    return panel;
  };
  var root = find(host, 'VK_HUD_ROOT');
  if (root && find(root, 'VK_FovCircle') && !find(root, 'VK_ESP')) {
    hud.SetAttributeString('vk_hud_ready', '1');
    return;
  }
  if (root) root.DeleteAsync(0);
  root = $.CreatePanel('Panel', host, 'VK_HUD_ROOT', {
    hittest: false,
    style: 'width:100%; height:100%; position:0px 0px 0px; flow-children:none; z-index:20; overflow:noclip;'
  });
  if (!root) {
    hud.SetAttributeString('vk_hud_ready', '0');
    return;
  }
  root.visible = false;

  var bomb = $.CreatePanel('Panel', root, 'VK_BombTimer', {
    hittest: false,
    style: 'width:180px; height:32px; horizontal-align:center; vertical-align:top; margin-top:64px; flow-children:right;'
  });
  bomb.visible = false;
  $.CreatePanel('Image', bomb, 'VK_BombSite', {
    hittest: false,
    textureheight: '26',
    style: 'width:26px; height:26px; vertical-align:center; margin-left:5px;'
  });
  $.CreatePanel('Label', bomb, 'VK_BombTime', {
    hittest: false,
    text: '',
    style: 'width:fill-parent-flow(1.0); font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:22px; font-weight:black; color:#ffffffff; mix-blend-mode:additive; vertical-align:center; text-align:center; text-shadow:0px 0px 3px 3 #000000ff;'
  });

  var plant = $.CreatePanel('Panel', root, 'VK_PlantAlert', {
    hittest: false,
    style: 'width:260px; height:40px; horizontal-align:center; vertical-align:top; margin-top:100px; flow-children:right; border-radius:5px; background-color:#0000007f;'
  });
  plant.visible = false;
  $.CreatePanel('Image', plant, 'VK_PlantIcon', {
    hittest: false,
    src: 's2r://panorama/images/icons/equipment/c4.svg',
    textureheight: '32',
    style: 'width:32px; height:32px; vertical-align:center; margin-left:5px;'
  });
  $.CreatePanel('Label', plant, 'VK_PlantTime', {
    hittest: false,
    text: '',
    style: 'width:fill-parent-flow(1.0); font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:26px; font-weight:black; color:#ffffffff; mix-blend-mode:additive; vertical-align:center; text-align:center; margin-right:5px; text-shadow:0px 0px 3px 3 #000000ff;'
  });

  var defuse = $.CreatePanel('Panel', root, 'VK_DefusingAlert', {
    hittest: false,
    style: 'width:260px; height:35px; horizontal-align:center; vertical-align:top; margin-top:100px; flow-children:right; border-radius:3px; background-color:#0000007f;'
  });
  defuse.visible = false;
  $.CreatePanel('Image', defuse, 'VK_DefuseIcon', {
    hittest: false,
    src: 's2r://panorama/images/icons/equipment/defuser.vsvg',
    textureheight: '25',
    style: 'width:25px; height:25px; vertical-align:center; margin-left:5px; wash-color:#77ddffff;'
  });
  $.CreatePanel('Label', defuse, 'VK_DefuseTime', {
    hittest: false,
    text: '',
    style: 'width:fill-parent-flow(1.0); font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:24px; font-weight:black; color:#ffffffff; mix-blend-mode:additive; vertical-align:center; text-align:center; text-shadow:0px 0px 3px 3 #000000ff;'
  });

  var debug = $.CreatePanel('Label', root, 'VK_Debug', {
    hittest: false,
    text: '',
    style: 'position:20px 96px 0px; font-size:14px; color:#eeeeeeff; background-color:#0a0a10b0; border-radius:5px; padding:6px 10px; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap;'
  });
  debug.visible = false;

  var fov = $.CreatePanel('Panel', root, 'VK_FovCircle', {
    hittest: false,
    style: 'width:2px; height:2px; position:0px 0px 0px; border:2px solid #ffffffb4; border-radius:1000px;'
  });
  fov.visible = false;

  hud.SetAttributeString('vk_hud_ready', '1');
})();"##;

/// Builds a compact update program for one frame.
pub fn update_script(
    frame: &Frame,
    in_game: bool,
    _screen_width: u32,
    _screen_height: u32,
    debug_text: &str,
    debug_enabled: bool,
) -> String {
    let mut script = String::with_capacity(1536 + frame.player_boxes.len() * 160);
    script.push_str(
        "(function(){var hud=$.GetContextPanel();var host=(hud.id==='Hud'&&hud.GetParent&&hud.GetParent())?hud.GetParent():hud;var find=function(p,n){if(!p)return null;var v=p.FindChildTraverse(n);if(!v&&p.FindChildInLayoutFile)v=p.FindChildInLayoutFile(n);return v;};var root=find(host,'VK_HUD_ROOT');if(!root){hud.SetAttributeString('vk_hud_ready','0');return;}",
    );
    script.push_str(if in_game {
        "root.visible=true;"
    } else {
        "root.visible=false;return;"
    });

    if let Some(timer) = &frame.bomb_timer {
        let icon = bombsite_icon(timer.bombsite);
        let defuse = timer.defuse_seconds_left;
        script.push_str("var b=root.FindChildTraverse('VK_BombTimer');if(b){b.visible=true;var bs=b.FindChildTraverse('VK_BombSite');if(bs){var icon=");
        script.push_str(&js_str(icon));
        script.push_str(";if(icon){bs.src=icon;bs.visible=true;}else{bs.visible=false;}}var bt=b.FindChildTraverse('VK_BombTime');if(bt)bt.text=");
        script.push_str(&js_str(&format!("{:.1}", timer.seconds_left)));
        script.push_str(";}");
        if let Some(defuse) = defuse {
            let color = if timer.can_be_defused {
                "#00b400ff"
            } else {
                "#ff0000ff"
            };
            script.push_str("var d=root.FindChildTraverse('VK_DefusingAlert');if(d){d.visible=true;var dt=d.FindChildTraverse('VK_DefuseTime');if(dt){dt.text=");
            script.push_str(&js_str(&format!("{defuse:.1}")));
            script.push_str(";dt.style.color=");
            script.push_str(&js_str(color));
            script.push_str(";}}");
        } else {
            script
                .push_str("var d=root.FindChildTraverse('VK_DefusingAlert');if(d)d.visible=false;");
        }
    } else {
        script.push_str("var b=root.FindChildTraverse('VK_BombTimer');if(b)b.visible=false;var d=root.FindChildTraverse('VK_DefusingAlert');if(d)d.visible=false;");
    }

    if let Some(alert) = &frame.plant_alert {
        script.push_str("var p=root.FindChildTraverse('VK_PlantAlert');if(p){p.visible=true;var pt=p.FindChildTraverse('VK_PlantTime');if(pt)pt.text=");
        script.push_str(&js_str(&format!("{:.1}", alert.seconds_to_arming_end)));
        script.push_str(";}");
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

    if let Some(circle) = &frame.fov_circle {
        let radius = circle.radius.clamp(0.0, 16384.0);
        let x = circle.x - radius;
        let y = circle.y - radius;
        script.push_str(
            "var f=root.FindChildTraverse('VK_FovCircle');if(f){f.visible=true;f.style.width=",
        );
        script.push_str(&js_str(&format!("{:.0}px", radius * 2.0)));
        script.push_str(";f.style.height=");
        script.push_str(&js_str(&format!("{:.0}px", radius * 2.0)));
        script.push_str(";f.style.borderRadius=");
        script.push_str(&js_str(&format!("{:.0}px", radius)));
        script.push_str(";f.style.position=");
        script.push_str(&js_str(&format!("{x:.0}px {y:.0}px 0px")));
        script.push_str(";}");
    } else {
        script.push_str("var f=root.FindChildTraverse('VK_FovCircle');if(f)f.visible=false;");
    }

    script.push_str("})();");
    script
}

fn bombsite_icon(site: i32) -> &'static str {
    match site {
        0 => "s2r://panorama/images/icons/ui/map_bombzone_a.vsvg",
        1 => "s2r://panorama/images/icons/ui/map_bombzone_b.vsvg",
        _ => "",
    }
}

pub(crate) fn weapon_icon(id: u16) -> Option<&'static str> {
    Some(match id {
        1 => "deagle",
        2 => "elite",
        3 => "fiveseven",
        4 => "glock",
        7 => "ak47",
        8 => "aug",
        9 => "awp",
        10 => "famas",
        11 => "g3sg1",
        13 => "galilar",
        14 => "m249",
        16 => "m4a1",
        17 => "mac10",
        19 => "p90",
        23 => "mp5sd",
        24 => "ump45",
        25 => "xm1014",
        26 => "bizon",
        27 => "mag7",
        28 => "negev",
        29 => "sawedoff",
        30 => "tec9",
        31 => "taser",
        32 => "hkp2000",
        33 => "mp7",
        34 => "mp9",
        35 => "nova",
        36 => "p250",
        38 => "scar20",
        39 => "sg556",
        40 => "ssg08",
        42 | 59 => "knife",
        43 => "flashbang",
        44 => "hegrenade",
        45 => "smokegrenade",
        46 => "molotov",
        47 => "decoy",
        48 => "incgrenade",
        49 => "c4",
        60 => "m4a1_silencer",
        61 => "usp_silencer",
        63 => "cz75a",
        64 => "revolver",
        _ => return None,
    })
}

pub(crate) fn arrow_color(team: u8, player_color: Option<u8>) -> [u8; 4] {
    let player = match player_color {
        Some(0) => Some([136, 206, 245, 255]),
        Some(1) => Some([29, 162, 132, 255]),
        Some(2) => Some([248, 246, 45, 255]),
        Some(3) => Some([255, 155, 37, 255]),
        Some(4) => Some([192, 54, 153, 255]),
        _ => None,
    };
    player.unwrap_or(match team {
        2 => [234, 190, 84, 255],
        3 => [150, 200, 250, 255],
        _ => [255, 255, 255, 255],
    })
}

pub(crate) fn health_color(health: i32) -> [u8; 4] {
    let fraction = health.clamp(0, 100) as f32 / 100.0;
    let color = crate::features::hsb_to_rgb(120.0 * fraction / 360.0, 0.7, 1.0, 255);
    [color.r, color.g, color.b, 255]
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
        assert!(!script.contains("VK_ESP"));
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
                player_color: None,
                weapon_id: Some(7),
                ammo: Some(30),
                flash_seconds: Some(2.5),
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
        assert!(script.contains("12.3"));
        assert!(script.contains("4.5"));
        assert!(script.contains("2.1"));
        assert!(script.contains("tick: 1"));
    }

    #[test]
    fn maps_common_weapons_and_bombsites() {
        assert_eq!(weapon_icon(7), Some("ak47"));
        assert_eq!(weapon_icon(60), Some("m4a1_silencer"));
        assert_eq!(weapon_icon(49), Some("c4"));
        assert_eq!(weapon_icon(999), None);
        assert!(bombsite_icon(0).ends_with("map_bombzone_a.vsvg"));
        assert!(bombsite_icon(1).ends_with("map_bombzone_b.vsvg"));
    }
}
