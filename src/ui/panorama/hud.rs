//! Panorama HUD panels.
//!
//! The panels are created once under the game's HUD layout root. Every update is
//! a compact JavaScript program that writes the current frame into those fixed
//! panels. This keeps the native surface tiny (only `RunScript`) and avoids
//! re-creating panels while the game is running.

use crate::features::Frame;

/// One-shot script that creates the HUD root and its fixed panels.
///
/// The bomb timer and the plant alert are children of the game's own
/// `ScoreAndTimeAndBomb` panel, exactly like Osiris' `BombTimer` and
/// `BombPlantAlert`. When that panel cannot be found they fall back to the
/// injected HUD root so the features still work.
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
    if (!panel) {
      try { panel = $('#' + name); } catch (e) {}
    }
    return panel;
  };
  var findLayout = function(parent, name) {
    if (!parent) return null;
    var panel = null;
    if (parent.FindChildInLayoutFile) panel = parent.FindChildInLayoutFile(name);
    if (!panel) panel = find(parent, name);
    return panel;
  };
  var team = findLayout(hud, 'HudTeamCounter');
  var score = findLayout(team, 'ScoreAndTimeAndBomb');
  var bombStatus = findLayout(score, 'BombStatus');
  var planted = findLayout(bombStatus, 'BombPlanted');
  var bombHost = score || host;
  try { hud.SetAttributeString('vk_hud_diag', 'team=' + (team ? 1 : 0) + ' score=' + (score ? 1 : 0) + ' status=' + (bombStatus ? 1 : 0) + ' planted=' + (planted ? 1 : 0)); } catch (e) {}
  var root = find(host, 'VK_HUD_ROOT');
  if (root && find(root, 'VK_FovCircle') && find(root, 'VK_Spectators') && find(root, 'VK_GameInfo') && find(root, 'VK_Debug') && find(bombHost, 'VK_BombTimer') && find(bombHost, 'VK_PlantAlert')) {
    hud.SetAttributeString('vk_hud_ready', '1');
    return;
  }
  if (root) root.DeleteAsync(0);
  var stale = [find(host, 'VK_BombTimer'), find(host, 'VK_PlantAlert')];
  for (var s = 0; s < stale.length; s++) {
    if (stale[s]) stale[s].DeleteAsync(0);
  }
  root = $.CreatePanel('Panel', host, 'VK_HUD_ROOT', {
    hittest: false,
    style: 'width:100%; height:100%; position:0px 0px 0px; flow-children:none; z-index:20; overflow:noclip;'
  });
  if (!root) {
    hud.SetAttributeString('vk_hud_ready', '0');
    return;
  }
  root.visible = false;

  var fallback = !score;
  var bombStyle = fallback
    ? 'width:180px; height:32px; horizontal-align:center; vertical-align:top; margin-top:64px; flow-children:right;'
    : 'width:100%; height:32px; flow-children:right;';
  var bomb = $.CreatePanel('Panel', bombHost, 'VK_BombTimer', {
    hittest: false,
    style: bombStyle
  });
  bomb.visible = false;
  $.CreatePanel('Image', bomb, 'VK_BombSite', {
    hittest: false,
    style: 'width:26px; height:26px; vertical-align:center; margin-left:5px;'
  });
  $.CreatePanel('Label', bomb, 'VK_BombTime', {
    hittest: false,
    text: '',
    style: 'width:fill-parent-flow(1.0); font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:22px; color:#ffffffff; mix-blend-mode:additive; vertical-align:center; text-align:center;'
  });

  var plantStyle = fallback
    ? 'width:260px; height:40px; horizontal-align:center; vertical-align:top; margin-top:100px; flow-children:right; border-radius:5px; background-color:#0000007f;'
    : 'width:100%; height:40px; position:0px 100px 0px; flow-children:right; border-radius:5px; background-color:#0000007f;';
  var plant = $.CreatePanel('Panel', bombHost, 'VK_PlantAlert', {
    hittest: false,
    style: plantStyle
  });
  plant.visible = false;
  plant.style.worldBlur = 'gaussian(2, 2, 2)';
  plant.style.backgroundImage = 'url("s2r://panorama/images/backgrounds/bluedots_large_png.vtex")';
  plant.style.backgroundSize = 'auto 390px';
  plant.style.backgroundImgOpacity = '0.04';
  var iconA = $.CreatePanel('Image', plant, 'VK_PlantIconA', {
    hittest: false,
    src: 's2r://panorama/images/icons/ui/chatwheel_sitea.vsvg',
    textureheight: '32',
    style: 'vertical-align:center; margin-left:5px;'
  });
  iconA.visible = false;
  var iconB = $.CreatePanel('Image', plant, 'VK_PlantIconB', {
    hittest: false,
    src: 's2r://panorama/images/icons/ui/chatwheel_siteb.vsvg',
    textureheight: '32',
    style: 'vertical-align:center; margin-left:5px;'
  });
  iconB.visible = false;
  $.CreatePanel('Label', plant, 'VK_PlantTime', {
    hittest: false,
    text: '',
    style: 'width:fill-parent-flow(1.0); font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:26px; color:#ffffffff; mix-blend-mode:additive; vertical-align:center; text-align:center; margin-right:5px;'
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

  var spec = $.CreatePanel('Panel', root, 'VK_Spectators', {
    hittest: false,
    style: 'width:230px; height:fit-children; position:20px 270px 0px; flow-children:down; padding:8px 10px 9px; border-radius:5px; background-color:gradient(linear, 0% 0%, 0% 100%, from(#0000008c), to(#00000014)); opacity:1;'
  });
  spec.visible = false;
  spec.style.worldBlur = 'gaussian(2, 2, 2)';
  spec.style.zIndex = '1000';
  $.CreatePanel('Label', spec, 'VK_SpecTitle', {
    hittest: false,
    text: 'SPECTATORS',
    style: 'width:100%; height:19px; margin-bottom:4px; border-bottom:1px solid #ffffff18; font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:12px; letter-spacing:1.2px; color:#d8e2e8ff; text-shadow:0px 1px 2px 2 #000000ff;'
  });
  for (var si = 0; si < 16; si++) {
    var srow = $.CreatePanel('Panel', spec, 'VK_SpecRow' + si, {
      hittest: false,
      style: 'width:100%; height:28px; flow-children:right;'
    });
    srow.visible = false;
    var savatar = null;
    try {
      savatar = $.CreatePanel('CSGOAvatarImage', srow, 'VK_SpecAvatar' + si, {
        hittest: false,
        style: 'width:24px; height:24px; vertical-align:center; margin-right:8px; border-radius:12px; background-color:#1b2732ff; border:1px solid #ffffff20;'
      });
    } catch (e) {
      savatar = $.CreatePanel('Panel', srow, 'VK_SpecAvatar' + si, {
        hittest: false,
        style: 'width:24px; height:24px; vertical-align:center; margin-right:8px; border-radius:12px; background-color:#1b2732ff; border:1px solid #ffffff20;'
      });
    }
    $.CreatePanel('Label', srow, 'VK_SpecName' + si, {
      hittest: false,
      text: '',
      style: 'width:fill-parent-flow(1.0); height:100%; vertical-align:center; transform:translateY(2px); font-family:Stratum2, notosans, "Arial Unicode MS"; font-size:15px; color:#f2f5f7ff; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap; text-overflow:ellipsis;'
    });
  }

  var fov = $.CreatePanel('Panel', root, 'VK_FovCircle', {
    hittest: false,
    style: 'width:2px; height:2px; position:0px 0px 0px; border:2px solid #ffffffb4; border-radius:1000px;'
  });
  fov.visible = false;

  var info = $.CreatePanel('Panel', root, 'VK_GameInfo', {
    hittest: false,
    style: 'width:360px; height:154px; horizontal-align:center; vertical-align:bottom; margin-bottom:25px; flow-children:none; z-index:30;'
  });
  info.visible = false;
  var mkBlock = function (id, align, vAlign, ml, mr, mt, mb, flow) {
    return $.CreatePanel('Panel', info, id, {
      hittest: false,
      style: 'width:fit-children; height:fit-children; horizontal-align:' + align + '; vertical-align:' + vAlign + '; margin-left:' + ml + 'px; margin-right:' + mr + 'px; margin-top:' + mt + 'px; margin-bottom:' + mb + 'px; flow-children:' + (flow || 'down') + ';'
    });
  };
  var mkLine = function (parent, id, text, style) {
    return $.CreatePanel('Label', parent, id, {
      hittest: false,
      text: text,
      style: style
    });
  };
  var mkMetric = function (parent, id, titleId, text, valueId, gap, valueStyle) {
    var metric = $.CreatePanel('Panel', parent, id, {
      hittest: false,
      style: 'width:fit-children; height:fit-children; flow-children:right; margin-right:' + gap + 'px;'
    });
    mkLine(metric, titleId, text, title + 'margin-right:3px;');
    mkLine(metric, valueId, '--', valueStyle || value);
  };
  var title = 'width:auto; font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:9px; letter-spacing:1.2px; color:#8ea0adff; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap; vertical-align:center;';
  var value = 'width:auto; font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:17px; color:#f4f8fbff; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap; vertical-align:center;';
  var tl = mkBlock('VK_GI_TopLeft', 'left', 'top', 18, 0, 104, 0, 'right');
  mkMetric(tl, 'VK_GI_PingMetric', 'VK_GI_PingTitle', 'PING', 'VK_GI_Ping', 4);
  mkMetric(tl, 'VK_GI_LossMetric', 'VK_GI_LossTitle', 'LOSS', 'VK_GI_Loss', 0);
  var tr = mkBlock('VK_GI_TopRight', 'right', 'top', 0, 18, 104, 0, 'right');
  mkMetric(tr, 'VK_GI_FpsMetric', 'VK_GI_FpsTitle', 'FPS', 'VK_GI_Fps', 4);
  mkMetric(tr, 'VK_GI_GpuMetric', 'VK_GI_GpuTitle', 'GPU', 'VK_GI_Gpu', 0);
  var bl = mkBlock('VK_GI_BottomLeft', 'left', 'bottom', 20, 0, 0, 0, 'right');
  mkMetric(bl, 'VK_GI_CpuMetric', 'VK_GI_CpuTitle', 'CPU', 'VK_GI_Cpu', 0, value + 'font-size:15px;');
  var br = mkBlock('VK_GI_BottomRight', 'right', 'bottom', 0, 20, 0, 0, 'right');
  mkMetric(br, 'VK_GI_MemMetric', 'VK_GI_MemTitle', 'MEM', 'VK_GI_Mem', 0, value + 'font-size:15px;');

  var dbg = $.CreatePanel('Panel', root, 'VK_Debug', {
    hittest: false,
    style: 'width:318px; height:fit-children; horizontal-align:center; vertical-align:bottom; margin-bottom:200px; flow-children:down; padding:9px 11px 10px; border-radius:5px; background-color:gradient(linear, 0% 0%, 0% 100%, from(#0000008c), to(#00000014));'
  });
  dbg.visible = false;
  dbg.style.worldBlur = 'gaussian(2, 2, 2)';
  var dbgTitle = 'width:100%; font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:12px; letter-spacing:1.2px; color:#d8e2e8ff; text-shadow:0px 1px 2px 2 #000000ff; padding-bottom:3px; margin-bottom:4px; border-bottom:1px solid #ffffff18;';
  var dbgHead = 'width:auto; font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:9px; letter-spacing:1.2px; color:#8ea0adff; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap; vertical-align:center;';
  var dbgVal = 'width:auto; font-family:Stratum2 Bold TF, "Arial Unicode MS"; font-size:13px; color:#f4f8fbff; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap; vertical-align:center;';
  var dbgSmall = 'width:auto; font-family:Stratum2, notosans, "Arial Unicode MS"; font-size:11px; color:#d8e2e8ff; text-shadow:0px 1px 2px 2 #000000ff; white-space:nowrap; vertical-align:center;';
  mkLine(dbg, 'VK_DbgTitle', 'DEBUG', dbgTitle);
  var dbgStats = $.CreatePanel('Panel', dbg, 'VK_DbgStats', { hittest:false, style:'width:100%; height:fit-children; flow-children:right; margin-bottom:1px;' });
  mkMetric(dbgStats, 'VK_DbgWeaponMetric', 'VK_DbgWeaponTitle', 'WEAPON', 'VK_DbgWeapon', 12, dbgVal);
  mkMetric(dbgStats, 'VK_DbgSpeedMetric', 'VK_DbgSpeedTitle', 'SPEED', 'VK_DbgSpeed', 0, dbgVal);
  var dbgCounts = $.CreatePanel('Panel', dbg, 'VK_DbgCounts', { hittest:false, style:'width:100%; height:fit-children; flow-children:right; margin-bottom:3px;' });
  mkMetric(dbgCounts, 'VK_DbgPlayersMetric', 'VK_DbgPlayersTitle', 'PLAYERS', 'VK_DbgPlayers', 12, dbgVal);
  mkMetric(dbgCounts, 'VK_DbgEnemiesMetric', 'VK_DbgEnemiesTitle', 'ENEMIES', 'VK_DbgEnemies', 0, dbgVal);
  mkLine(dbg, 'VK_DbgEnabled', '', dbgSmall + 'width:100%; margin-bottom:4px; text-overflow:ellipsis;');
  mkLine(dbg, 'VK_DbgCombatTitle', 'COMBAT', dbgHead + 'width:100%; margin-top:2px; margin-bottom:2px;');
  for (var ci = 0; ci < 3; ci++) {
    var crow = $.CreatePanel('Panel', dbg, 'VK_DbgCombatRow' + ci, { hittest:false, style:'width:100%; height:fit-children; flow-children:right; margin-bottom:1px;' });
    crow.visible = false;
    mkLine(crow, 'VK_DbgCombatName' + ci, '', dbgHead + 'width:62px;');
    mkLine(crow, 'VK_DbgCombatDetail' + ci, '', dbgSmall + 'width:fill-parent-flow(1.0); text-align:right;');
  }
  mkLine(dbg, 'VK_DbgHotTitle', 'TOP 5 MODULES', dbgHead + 'width:100%; margin-top:3px; margin-bottom:2px;');
  for (var hi = 0; hi < 5; hi++) {
    var hrow = $.CreatePanel('Panel', dbg, 'VK_DbgHotRow' + hi, { hittest:false, style:'width:100%; height:fit-children; flow-children:right; margin-bottom:1px;' });
    hrow.visible = false;
    mkLine(hrow, 'VK_DbgHotName' + hi, '', dbgSmall + 'width:fill-parent-flow(1.0); text-overflow:ellipsis;');
    mkLine(hrow, 'VK_DbgHotMs' + hi, '', dbgSmall + 'width:52px; text-align:right; color:#8ea0adff;');
  }

  hud.SetAttributeString('vk_hud_ready', '1');
})();"##;

/// Builds a compact update program for one frame.
pub fn update_script(
    frame: &Frame,
    in_game: bool,
    _screen_width: u32,
    _screen_height: u32,
    debug_enabled: bool,
    hide_bombs: bool,
) -> String {
    let mut script = String::with_capacity(2048 + frame.player_boxes.len() * 160);
    script.push_str(
        "(function(){var hud=$.GetContextPanel();var host=(hud.id==='Hud'&&hud.GetParent&&hud.GetParent())?hud.GetParent():hud;var find=function(p,n){if(!p)return null;var v=p.FindChildTraverse(n);if(!v&&p.FindChildInLayoutFile)v=p.FindChildInLayoutFile(n);if(!v){try{v=$('#'+n);}catch(e){}}return v;};var findLayout=function(p,n){if(!p)return null;var v=null;if(p.FindChildInLayoutFile)v=p.FindChildInLayoutFile(n);if(!v)v=find(p,n);return v;};var team=findLayout(hud,'HudTeamCounter');var score=findLayout(team,'ScoreAndTimeAndBomb');var bombStatus=findLayout(score,'BombStatus');var planted=findLayout(bombStatus,'BombPlanted');var root=find(host,'VK_HUD_ROOT');if(!root){hud.SetAttributeString('vk_hud_ready','0');return;}var bomb=find(host,'VK_BombTimer');var plant=find(host,'VK_PlantAlert');if(!bomb||!plant){hud.SetAttributeString('vk_hud_ready','0');return;}if(score&&bomb.GetParent&&bomb.GetParent()!==score){hud.SetAttributeString('vk_hud_ready','0');return;}var hideDefuse=function(){var d=find(root,'VK_DefusingAlert');if(d)d.visible=false;};",
    );
    script.push_str(if in_game {
        "root.visible=true;"
    } else {
        "root.visible=false;bomb.visible=false;plant.visible=false;hideDefuse();var dbg=find(root,'VK_Debug');if(dbg)dbg.visible=false;var f=find(root,'VK_FovCircle');if(f)f.visible=false;return;"
    });

    if hide_bombs {
        script.push_str("bomb.visible=false;plant.visible=false;hideDefuse();");
    }

    if let Some(timer) = &frame.bomb_timer {
        if !hide_bombs {
            let icon = bombsite_icon(timer.bombsite);
            script.push_str("if(!planted||planted.visible){bomb.visible=true;var bs=find(bomb,'VK_BombSite');if(bs){var icon=");
            script.push_str(&js_str(icon));
            script.push_str(";if(icon){bs.src=icon;bs.visible=true;}else{bs.visible=false;}}var bt=find(bomb,'VK_BombTime');if(bt)bt.text=");
            script.push_str(&js_str(&countdown_text(timer.seconds_left)));
            script.push_str(";}else{bomb.visible=false;}");
            if let Some(defuse) = timer.defuse_seconds_left {
                let color = if timer.can_be_defused {
                    "#00b400ff"
                } else {
                    "#ff0000ff"
                };
                script.push_str("var d=find(root,'VK_DefusingAlert');if(d){d.visible=true;var dt=find(d,'VK_DefuseTime');if(dt){dt.text=");
                script.push_str(&js_str(&countdown_text(defuse)));
                script.push_str(";dt.style.color=");
                script.push_str(&js_str(color));
                script.push_str(";}}");
            } else {
                script.push_str("hideDefuse();");
            }
        }
    } else {
        script.push_str("bomb.visible=false;hideDefuse();");
    }

    if hide_bombs {
        script.push_str("plant.visible=false;");
    } else if let Some(alert) = &frame.plant_alert {
        let background = plant_background(alert.can_finish_arming_before_round_end);
        let color = plant_timer_color(alert.can_finish_arming_before_round_end);
        let site_a = alert.bombsite == Some(0);
        let site_b = alert.bombsite == Some(1);
        script.push_str("plant.visible=true;plant.style.backgroundColor=");
        script.push_str(&js_str(background));
        script.push_str(";var ia=find(plant,'VK_PlantIconA');if(ia)ia.visible=");
        script.push_str(if site_a { "true" } else { "false" });
        script.push_str(";var ib=find(plant,'VK_PlantIconB');if(ib)ib.visible=");
        script.push_str(if site_b { "true" } else { "false" });
        script.push_str(";var pt=find(plant,'VK_PlantTime');if(pt){pt.text=");
        script.push_str(&js_str(&countdown_text(alert.seconds_to_arming_end)));
        script.push_str(";pt.style.color=");
        script.push_str(&js_str(color));
        script.push_str(";}");
    } else {
        script.push_str("plant.visible=false;");
    }

    if let (true, Some(debug)) = (debug_enabled, &frame.debug) {
        script.push_str("var dbg=find(root,'VK_Debug');if(dbg){dbg.visible=true;");
        let speed = debug
            .speed
            .map(|speed| format!("{speed:.0} u/s"))
            .unwrap_or_else(|| "--".to_owned());
        let players = debug.players.to_string();
        let enemies = debug.enemies.to_string();
        for (id, text) in [
            ("VK_DbgWeapon", debug.weapon.as_str()),
            ("VK_DbgSpeed", speed.as_str()),
            ("VK_DbgPlayers", players.as_str()),
            ("VK_DbgEnemies", enemies.as_str()),
            ("VK_DbgEnabled", debug.enabled.as_str()),
        ] {
            script.push_str("var x=find(dbg,'");
            script.push_str(id);
            script.push_str("');if(x)x.text=");
            script.push_str(&js_str(text));
            script.push(';');
        }
        for (index, row) in debug.combat.iter().take(3).enumerate() {
            let detail = format!("{} · {} · {}", row.bind, row.state, row.target);
            script.push_str("var r=find(dbg,'VK_DbgCombatRow");
            script.push_str(&index.to_string());
            script.push_str("');if(r){r.visible=true;");
            for (id, text) in [
                (format!("VK_DbgCombatName{index}"), row.name.clone()),
                (format!("VK_DbgCombatDetail{index}"), detail),
            ] {
                script.push_str("var x=find(r,'");
                script.push_str(&id);
                script.push_str("');if(x){x.text=");
                script.push_str(&js_str(&text));
                if id.starts_with("VK_DbgCombatDetail") {
                    script.push_str(";x.style.color=");
                    script.push_str(&js_str(if row.active { "#7cff9cff" } else { "#d8e2e8ff" }));
                }
                script.push_str(";}");
            }
            script.push('}');
        }
        for index in debug.combat.len().min(3)..3 {
            script.push_str("var r=find(dbg,'VK_DbgCombatRow");
            script.push_str(&index.to_string());
            script.push_str("');if(r)r.visible=false;");
        }
        for (index, row) in debug.hot.iter().take(5).enumerate() {
            let name = format!("{}.{}", row.module, row.function);
            let millis = format!("{:.2} ms", row.millis);
            script.push_str("var r=find(dbg,'VK_DbgHotRow");
            script.push_str(&index.to_string());
            script.push_str("');if(r){r.visible=true;");
            for (id, text) in [
                (format!("VK_DbgHotName{index}"), name),
                (format!("VK_DbgHotMs{index}"), millis),
            ] {
                script.push_str("var x=find(r,'");
                script.push_str(&id);
                script.push_str("');if(x)x.text=");
                script.push_str(&js_str(&text));
                script.push(';');
            }
            script.push('}');
        }
        for index in debug.hot.len().min(5)..5 {
            script.push_str("var r=find(dbg,'VK_DbgHotRow");
            script.push_str(&index.to_string());
            script.push_str("');if(r)r.visible=false;");
        }
        script.push('}');
    } else {
        script.push_str("var dbg=find(root,'VK_Debug');if(dbg)dbg.visible=false;");
    }

    if let Some(circle) = &frame.fov_circle {
        let radius = circle.radius.clamp(0.0, 16384.0);
        let x = circle.x - radius;
        let y = circle.y - radius;
        script.push_str("var f=find(root,'VK_FovCircle');if(f){f.visible=true;f.style.width=");
        script.push_str(&js_str(&format!("{:.0}px", radius * 2.0)));
        script.push_str(";f.style.height=");
        script.push_str(&js_str(&format!("{:.0}px", radius * 2.0)));
        script.push_str(";f.style.borderRadius=");
        script.push_str(&js_str(&format!("{:.0}px", radius)));
        script.push_str(";f.style.position=");
        script.push_str(&js_str(&format!("{x:.0}px {y:.0}px 0px")));
        script.push_str(";}");
    } else {
        script.push_str("var f=find(root,'VK_FovCircle');if(f)f.visible=false;");
    }

    if frame.spectators.is_empty() {
        script.push_str("var spec=find(root,'VK_Spectators');if(spec)spec.visible=false;");
    } else {
        script.push_str("var spec=find(root,'VK_Spectators');if(spec){spec.visible=true;var radar=findLayout(hud,'HudRadar');if(!radar)radar=findLayout(hud,'HudTopLeft');if(radar){var origin=root.GetParent?root.GetParent():null;var sx=0;var sy=0;var sp=radar;for(var sd=0;sp&&sp!==origin&&sd<16;sd++){sx+=sp.actualxoffset||0;sy+=sp.actualyoffset||0;sp=sp.GetParent?sp.GetParent():null;}var sh=radar.actuallayoutheight||radar.actualheight||220;spec.style.position=Math.round(sx)+'px '+Math.round(sy+sh+8)+'px 0px';}");
        for (index, spectator) in frame.spectators.iter().take(16).enumerate() {
            let name = if spectator.name.is_empty() {
                "Unknown"
            } else {
                spectator.name.as_str()
            };
            let color = if spectator.name.is_empty() {
                "#ff5a5aff"
            } else {
                "#e8ecf0ff"
            };
            let steam_id = spectator
                .steam_id
                .map(|steam_id| steam_id.to_string())
                .unwrap_or_default();
            script.push_str(&format!(
                "var r=find(spec,'VK_SpecRow{index}');if(r){{r.visible=true;var n=find(r,'VK_SpecName{index}');if(n){{n.text={};n.style.color={};}}var a=find(r,'VK_SpecAvatar{index}');if(a){{var sid={};if(a.GetAttributeString('vk_steam','!')!==sid){{a.SetAttributeString('vk_steam',sid);if(sid){{try{{a.PopulateFromSteamID(sid);}}catch(e){{}}}}else{{try{{a.SetImage('s2r://panorama/images/icons/ui/player.vsvg');}}catch(e){{}}}}}}}}}}",
                js_str(name),
                js_str(color),
                js_str(&steam_id),
            ));
        }
        for index in frame.spectators.len().min(16)..16 {
            script.push_str(&format!(
                "var r=find(spec,'VK_SpecRow{index}');if(r)r.visible=false;"
            ));
        }
        script.push('}');
    }

    if let Some(info) = &frame.game_info {
        let ping = info
            .ping_ms
            .map(|ping| format!("{ping} ms"))
            .unwrap_or_else(|| "--".to_owned());
        let loss = info
            .loss_percent
            .filter(|loss| loss.is_finite())
            .map(|loss| format!("{:.1}%", loss.clamp(0.0, 100.0)))
            .unwrap_or_else(|| "--".to_owned());
        let fps = if info.fps.is_finite() && info.fps > 0.0 {
            format!("{:.0}", info.fps.min(2000.0))
        } else {
            "--".to_owned()
        };
        let gpu = info
            .gpu_percent
            .filter(|gpu| gpu.is_finite())
            .map(|gpu| format!("{:.0}%", gpu.clamp(0.0, 100.0)))
            .unwrap_or_else(|| "--".to_owned());
        let cpu = if info.cpu_percent.is_finite() {
            format!("{:.1}%", info.cpu_percent.clamp(0.0, 999.0))
        } else {
            "--".to_owned()
        };
        let memory = if info.memory_mb.is_finite() && info.memory_mb > 0.0 {
            format!("{:.0} MB", info.memory_mb)
        } else {
            "--".to_owned()
        };

        script.push_str("var gi=find(root,'VK_GameInfo');if(gi){gi.visible=true;");
        for (id, text) in [
            ("VK_GI_Ping", ping.as_str()),
            ("VK_GI_Loss", loss.as_str()),
            ("VK_GI_Fps", fps.as_str()),
            ("VK_GI_Gpu", gpu.as_str()),
            ("VK_GI_Cpu", cpu.as_str()),
            ("VK_GI_Mem", memory.as_str()),
        ] {
            script.push_str("var x=find(gi,'");
            script.push_str(id);
            script.push_str("');if(x)x.text=");
            script.push_str(&js_str(text));
            script.push(';');
        }
        script.push('}');
    } else {
        script.push_str("var gi=find(root,'VK_GameInfo');if(gi)gi.visible=false;");
    }

    script.push_str("})();");
    script
}

/// Formats a countdown the same way Osiris does: `int(seconds)` and the tenth
/// digit as `int(seconds * 10) % 10`, so 3.96 renders as `3.9`, not `4.0`.
pub(crate) fn countdown_text(seconds: f32) -> String {
    let seconds = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    format!("{}.{}", seconds as i32, (seconds * 10.0) as i32 % 10)
}

fn bombsite_icon(site: i32) -> &'static str {
    match site {
        0 => "s2r://panorama/images/icons/ui/map_bombzone_a.vsvg",
        1 => "s2r://panorama/images/icons/ui/map_bombzone_b.vsvg",
        _ => "",
    }
}

fn plant_background(can_finish_arming: Option<bool>) -> &'static str {
    match can_finish_arming {
        Some(true) => "#004d007f",
        Some(false) => "#4d00007f",
        None => "#0000007f",
    }
}

fn plant_timer_color(can_finish_arming: Option<bool>) -> &'static str {
    match can_finish_arming {
        Some(true) => "#00b400ff",
        Some(false) => "#ff0000ff",
        None => "#ffffffff",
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
    use crate::features::{
        BombTimerView, DebugCombatRow, DebugView, GameInfoView, PlantAlertView, PlayerBox,
        SpectatorView,
    };
    use crate::core::profile::ProfileRow;

    #[test]
    fn empty_frame_hides_everything() {
        let script = update_script(&Frame::default(), true, 1920, 1080, false, false);
        assert!(script.contains("root.visible=true"));
        assert!(script.contains("bomb.visible=false"));
        assert!(script.contains("plant.visible=false"));
        assert!(script.contains("VK_GameInfo"));
        assert!(!script.contains("VK_ESP"));
    }

    #[test]
    fn update_clears_the_ready_flag_when_the_root_is_gone() {
        let script = update_script(&Frame::default(), true, 1920, 1080, false, false);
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
                bombsite: Some(1),
                can_finish_arming_before_round_end: Some(false),
            }),
            debug: Some(DebugView {
                weapon: "AK-47".to_owned(),
                speed: Some(250.0),
                players: 10,
                enemies: 5,
                enabled: "aim · esp".to_owned(),
                combat: vec![DebugCombatRow {
                    name: "AIMBOT".to_owned(),
                    bind: "Mouse 5 hold".to_owned(),
                    state: "ACTIVE".to_owned(),
                    target: "#7 enemy 87hp".to_owned(),
                    active: true,
                }],
                hot: vec![ProfileRow {
                    module: "game".to_owned(),
                    function: "snapshot.players".to_owned(),
                    millis: 1.23,
                }],
            }),
            ..Frame::default()
        };
        let script = update_script(&frame, true, 1920, 1080, true, false);
        assert!(script.contains("12.3"));
        assert!(script.contains("4.5"));
        assert!(script.contains("2.1"));
        assert!(script.contains("VK_DbgWeapon"));
        assert!(script.contains("AK-47"));
        assert!(script.contains("250 u/s"));
        assert!(script.contains("#7 enemy 87hp"));
        assert!(script.contains("game.snapshot.players"));
        assert!(script.contains("1.23 ms"));
        assert!(script.contains("#7cff9cff"));
        assert!(script.contains("VK_PlantIconB"));
        assert!(script.contains("#4d00007f"));
        assert!(script.contains("#ff0000ff"));
    }

    #[test]
    fn spectator_rows_render_avatars_and_flag_missing_names() {
        let frame = Frame {
            spectators: vec![
                SpectatorView {
                    name: "observer".to_owned(),
                    steam_id: Some(76561198000000000),
                },
                SpectatorView {
                    name: String::new(),
                    steam_id: None,
                },
            ],
            ..Frame::default()
        };
        let script = update_script(&frame, true, 1920, 1080, false, false);
        assert!(script.contains("VK_SpecRow0"));
        assert!(script.contains("observer"));
        assert!(script.contains("76561198000000000"));
        assert!(script.contains("PopulateFromSteamID"));
        assert!(script.contains("Unknown"));
        assert!(script.contains("#ff5a5aff"));
        assert!(script.contains("VK_SpecRow2'"));
        assert!(CREATE_SCRIPT.contains("VK_Spectators"));
        assert!(CREATE_SCRIPT.contains("gradient(linear"));
        assert!(CREATE_SCRIPT.contains("worldBlur"));
        assert!(CREATE_SCRIPT.contains("transform:translateY(2px)"));
    }

    #[test]
    fn game_info_renders_values_without_its_own_circle() {
        let frame = Frame {
            game_info: Some(GameInfoView {
                ping_ms: Some(27),
                loss_percent: Some(0.4),
                fps: 238.7,
                cpu_percent: 12.34,
                gpu_percent: Some(41.0),
                memory_mb: 512.0,
            }),
            ..Frame::default()
        };
        let script = update_script(&frame, true, 1920, 1080, false, false);
        assert!(script.contains("VK_GameInfo"));
        assert!(script.contains("27 ms"));
        assert!(script.contains("0.4%"));
        assert!(script.contains("239"));
        assert!(script.contains("12.3%"));
        assert!(script.contains("41%"));
        assert!(script.contains("512 MB"));
        assert!(!CREATE_SCRIPT.contains("VK_GI_Badge"));
        assert!(!CREATE_SCRIPT.contains("VK_GI_VLine"));
        assert!(!CREATE_SCRIPT.contains("border-radius:110px"));
    }

    #[test]
    fn countdown_uses_osiris_truncation() {
        assert_eq!(countdown_text(12.34), "12.3");
        assert_eq!(countdown_text(3.99), "3.9");
        assert_eq!(countdown_text(0.0), "0.0");
        assert_eq!(countdown_text(-2.0), "0.0");
        assert_eq!(countdown_text(f32::NAN), "0.0");
    }

    #[test]
    fn plant_colours_follow_round_end() {
        assert_eq!(plant_background(Some(true)), "#004d007f");
        assert_eq!(plant_background(Some(false)), "#4d00007f");
        assert_eq!(plant_background(None), "#0000007f");
        assert_eq!(plant_timer_color(Some(true)), "#00b400ff");
        assert_eq!(plant_timer_color(Some(false)), "#ff0000ff");
        assert_eq!(plant_timer_color(None), "#ffffffff");
    }

    #[test]
    fn maps_common_weapons_and_bombsites() {
        assert_eq!(weapon_icon(7), Some("ak47"));
        assert_eq!(weapon_icon(60), Some("m4a1_silencer"));
        assert_eq!(weapon_icon(49), Some("c4"));
        assert_eq!(weapon_icon(999), None);
        assert!(bombsite_icon(0).ends_with("map_bombzone_a.vsvg"));
        assert!(bombsite_icon(1).ends_with("map_bombzone_b.vsvg"));
        assert!(CREATE_SCRIPT.contains("chatwheel_sitea.vsvg"));
        assert!(CREATE_SCRIPT.contains("chatwheel_siteb.vsvg"));
        assert!(CREATE_SCRIPT.contains("ScoreAndTimeAndBomb"));
    }
}
