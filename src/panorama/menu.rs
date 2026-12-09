//! Panorama menu generated from the live [`Config`].
//!
//! The Rust side owns the control list: every widget writes a real config key.
//! The injected script only draws; commands travel back through the `vk_cmd`
//! attribute on the host panel, which the game thread polls.

use crate::config::Config;

const KEY_MODES: &[(&str, &str)] = &[("hold", "Hold"), ("toggle", "Toggle")];
const TARGETING_MODES: &[(&str, &str)] = &[("fov", "FOV"), ("distance", "Distance")];
const HEAD_MODES: &[(&str, &str)] = &[("off", "Off"), ("on", "On"), ("smart", "Smart")];
const AFTER_SHOT_MODES: &[(&str, &str)] =
    &[("off", "Off"), ("constant", "Constant"), ("smart", "Smart")];
const COLOR_MODES: &[(&str, &str)] = &[
    ("player", "Player"),
    ("team", "Team"),
    ("custom", "Custom"),
    ("visibility", "Visible / Invisible"),
];
const CHAMS_STYLES: &[(&str, &str)] = &[
    ("flat", "Flat"),
    ("metallic", "Metallic"),
    ("glow", "Glow"),
    ("texture", "Texture"),
];
const HOTKEYS: &[(&str, &str)] = &[
    ("none", "None"),
    ("mouse1", "Mouse 1"),
    ("mouse2", "Mouse 2"),
    ("mouse4", "Mouse 4"),
    ("mouse5", "Mouse 5"),
    ("alt", "Alt"),
    ("ctrl", "Ctrl"),
    ("shift", "Shift"),
    ("space", "Space"),
    ("key:8", "E"),
    ("key:20", "Q"),
    ("key:9", "F"),
    ("key:7", "D"),
    ("key:22", "S"),
];

/// Builds a show/hide script for one of the two menu hosts.
///
/// Each context publishes its own function names (`vkShowHud`/`vkHideHud` or
/// `vkShowMain`/`vkHideMain`) so both menus can be driven without overwriting
/// the other one.
pub fn action_script(role: &str, action: &str) -> String {
    let call = format!("vk{action}{role}");
    format!(
        r##"(function(){{
  var api = (typeof UiToolkitAPI !== 'undefined' && UiToolkitAPI.GetGlobalObject) ? UiToolkitAPI.GetGlobalObject() : null;
  if (api && typeof api.{call} === 'function') {{ api.{call}(); return; }}
  $.GetContextPanel().SetAttributeString('vk_ready', '0');
  $.GetContextPanel().SetAttributeString('vk_menu_failed', '1');
}})()"##
    )
}

/// Builds the one-shot script that creates the menu and its initial values.
const CREATE_TEMPLATE: &str = r##"(function(){
  var data = __DATA__;
  var context = $.GetContextPanel();
  var role = '__ROLE__';
  context.SetAttributeString('vk_menu_failed', '0');
  var find = function (parent, name) {
    if (!parent) return null;
    var panel = parent.FindChildTraverse(name);
    if (!panel && parent.FindChildInLayoutFile) panel = parent.FindChildInLayoutFile(name);
    return panel;
  };
  // The injected HUD context is the inner #Hud panel, whose children do not
  // reliably receive mouse input. Put the HUD menu next to it under the layout
  // root (CSGOHud) instead, while keeping command attributes on the context.
  // The HUD variant goes under CSGOHud. The main-menu variant goes under the
  // unblurred input layer (#MainMenuInput), not #JsMainMenuContent: the game
  // applies a gaussian blur to #MainMenuCore, which would blur the menu too.
  var host = context;
  if (role === 'Hud') {
    if (context.GetParent && context.GetParent()) host = context.GetParent();
  } else {
    var content = $('#MainMenuInput');
    if (!content) content = $('#JsMainMenuContent');
    if (content) host = content;
  }
  var rootId = 'VK_MENU_ROOT';
  var menuRoot = function () { return find(host, rootId); };
  var setMenuBlur = function (enabled) {
    if (role !== 'Main') return;
    try {
      var blur = enabled ? '' : 'none';
      var core = $('#MainMenuCore');
      if (core) core.style.blur = blur;
      var bg = $('#MainMenuBackground');
      if (bg) bg.style.blur = blur;
      var input = $('#MainMenuInput');
      if (input) input.style.blur = blur;
    } catch (e) {}
  };
  var releaseInput = function (root) {
    if (!root) return;
    var handle = root.GetAttributeString('vk_deny', '');
    if (!handle) return;
    root.SetAttributeString('vk_deny', '');
    try { UiToolkitAPI.ReleaseDenyInputFlagsToGame(handle); }
    catch (e) { $.Msg('VK: release input failed: ' + e); }
  };
  var hideMenu = function () {
    var root = menuRoot();
    if (root) {
      try { $.DispatchEvent('DropInputFocus', root); }
      catch (e) { $.Msg('VK: drop input focus failed: ' + e); }
      releaseInput(root);
      if (root.SetMouseCapture) root.SetMouseCapture(false);
      root.visible = false;
      setMenuBlur(true);
    }
    context.SetAttributeString('vk_menu_open', '0');
  };
  var isShown = function (root) {
    if (!root) return false;
    var panel = root;
    for (var depth = 0; panel && depth < 16; ++depth) {
      var visible = panel.visible;
      try { if (panel.IsVisible) visible = panel.IsVisible(); } catch (e) {}
      if (!visible) return false;
      panel = panel.GetParent ? panel.GetParent() : null;
    }
    return true;
  };
  var showMenu = function () {
    var root = menuRoot();
    if (!root) {
      context.SetAttributeString('vk_ready', '0');
      context.SetAttributeString('vk_menu_failed', '1');
      context.SetAttributeString('vk_menu_open', '0');
      return;
    }
    root.visible = true;
    setMenuBlur(false);
    if (root.SetFocus) root.SetFocus();
    try { $.DispatchEvent('SetInputFocus', root); }
    catch (e) { $.Msg('VK: set input focus failed: ' + e); }
    if (root.SetMouseCapture) root.SetMouseCapture(true);
    if (!root.GetAttributeString('vk_deny', '') && typeof UiToolkitAPI !== 'undefined' && UiToolkitAPI.AddDenyInputFlagsToGame) {
      try {
        var handle = UiToolkitAPI.AddDenyInputFlagsToGame(root, 'ebolbMenu', 'ShareMouse');
        if (handle) root.SetAttributeString('vk_deny', String(handle));
      } catch (e) { $.Msg('VK: input capture failed: ' + e); }
    }
    if (!isShown(root)) {
      hideMenu();
      context.SetAttributeString('vk_menu_failed', '1');
      return;
    }
    context.SetAttributeString('vk_menu_open', '1');
  };
  var toggleMenu = function () {
    context.SetAttributeString('vk_menu_failed', '0');
    var root = menuRoot();
    if (!root) {
      context.SetAttributeString('vk_ready', '0');
      context.SetAttributeString('vk_menu_failed', '1');
      return;
    }
    if (root.visible) {
      var visible = isShown(root);
      hideMenu();
      if (!visible) context.SetAttributeString('vk_menu_failed', '1');
    } else {
      showMenu();
    }
  };
  try {
    var api = (typeof UiToolkitAPI !== 'undefined' && UiToolkitAPI.GetGlobalObject) ? UiToolkitAPI.GetGlobalObject() : null;
    if (api) {
      api['vkToggle' + role] = toggleMenu;
      api['vkShow' + role] = showMenu;
      api['vkHide' + role] = hideMenu;
    }
  } catch (e) { $.Msg('VK: menu global publish failed: ' + e); }
  var root = menuRoot();
  if (root && !find(root, 'VK_Window')) {
    root.DeleteAsync(0);
    root = null;
  }
  if (!root) {
    root = $.CreatePanel('Panel', host, rootId, {
      hittest: true,
      hittestchildren: true,
      style: 'width:100%; height:100%; position:0px 0px 0px; flow-children:none; z-index:100; overflow:noclip; background-color:#00000000;'
    });
    root.visible = false;
    setMenuBlur(true);
    root.SetAttributeString('vk_deny', '');
    context.SetAttributeString('vk_menu_open', '0');

    var win = $.CreatePanel('Panel', root, 'VK_Window', {
      hittest: true,
      hittestchildren: true,
      style: 'width:960px; height:620px; horizontal-align:center; vertical-align:center; flow-children:down; overflow:noclip;' +
        'font-family:Stratum2, notosans, "Arial Unicode MS";' +
        'background-color:#14202bf2; background-image:url("s2r://panorama/images/backgrounds/bluedots_large_png.vtex"); background-size:360px 360px; background-img-opacity:0.04;' +
        'border:1px solid #444444ff; border-radius:3px; box-shadow:#00000080 0px 4px 16px 0px;'
    });

    var accent = $.CreatePanel('Panel', win, 'VK_Accent', {
      hittest: false,
      style: 'width:100%; height:1px; background-color:#3281acff; opacity:1;'
    });

    var header = $.CreatePanel('Panel', win, 'VK_Header', {
      style: 'width:100%; height:72px; flow-children:right; padding-left:26px; padding-right:18px;'
    });
    var brand = $.CreatePanel('Panel', header, '', {
      style: 'width:fill-parent-flow(1); height:100%; flow-children:down; vertical-align:center;'
    });
    $.CreatePanel('Label', brand, '', {
      text: 'EBOLB',
      style: 'font-size:26px; font-weight:bold; color:#cccccc; letter-spacing:3px; margin-top:15px;'
    });
    $.CreatePanel('Label', brand, '', {
      text: 'CS2 / INTERNAL',
      style: 'font-size:11px; color:#828d99; letter-spacing:2px; margin-top:2px;'
    });
    $.CreatePanel('Label', header, '', {
      text: 'CS2',
      style: 'font-size:11px; color:#82d8ff; background-color:#1e2d3d; border:1px solid #444444; border-radius:3px; padding:4px 10px; margin-right:10px; vertical-align:center; letter-spacing:1px;'
    });
    var close = $.CreatePanel('Button', header, 'VK_Close', {
      style: 'width:32px; height:32px; background-color:#1e2d3d; border:1px solid #444444; border-radius:3px; vertical-align:center;'
    });
    $.CreatePanel('Label', close, '', {
      text: 'X',
      style: 'font-size:14px; color:#cccccc; horizontal-align:center; vertical-align:center;'
    });
    close.SetPanelEvent('onactivate', hideMenu);
    close.SetPanelEvent('onmouseover', function () {
      close.style.backgroundColor = '#ff5a5a22';
      close.style.borderColor = '#ff8a8a55';
    });
    close.SetPanelEvent('onmouseout', function () {
      close.style.backgroundColor = '#1e2d3d';
      close.style.borderColor = '#444444';
    });

    var body = $.CreatePanel('Panel', win, 'VK_Body', {
      style: 'width:100%; height:fill-parent-flow(1); flow-children:right;'
    });
    var tabs = $.CreatePanel('Panel', body, 'VK_Tabs', {
      style: 'width:206px; height:100%; padding:16px 12px; flow-children:down; background-color:#0e171f; border-right:1px solid #2a3947;'
    });
    var pagesRoot = $.CreatePanel('Panel', body, 'VK_Content', {
      style: 'width:fill-parent-flow(1); height:100%; overflow:scroll; flow-children:down; padding:24px 26px;'
    });

    var tabButtons = [];
    var tabDots = [];
    var tabLabels = [];
    var pages = [];
    var activeTab = 0;
    var showPage = function (index) {
      activeTab = index;
      for (var i = 0; i < pages.length; ++i) {
        var active = i === index;
        pages[i].visible = active;
        tabButtons[i].style.backgroundColor = active ? '#0d354aff' : '#00000000';
        tabButtons[i].style.borderColor = active ? '#3281acff' : '#00000000';
        tabDots[i].style.backgroundColor = active ? '#82d8ff' : '#00000000';
        tabLabels[i].style.color = active ? '#82d8ff' : '#828d99';
      }
    };

    var emit = function (key, value) {
      var old = context.GetAttributeString('vk_cmd', '');
      context.SetAttributeString('vk_cmd', old + key + '=' + value + '\n');
    };

    var toggleStyle = function (button, on) {
      button.style.backgroundColor = on ? '#3281acff' : '#1e2d3d';
      button.style.borderColor = on ? '#82d8ff' : '#444444';
      button.Children()[0].style.color = on ? '#ffffff' : '#828d99';
    };

    var fmtNumber = function (value, setting) {
      if (setting.decimals === 0) return String(Math.round(value)) + setting.suffix;
      return Number(value).toFixed(setting.decimals) + setting.suffix;
    };

    var addFlag = function (parent, setting) {
      var row = $.CreatePanel('Panel', parent, '', {
        style: 'width:100%; height:44px; flow-children:right; margin-top:4px; border-top:1px solid #2a3947;'
      });
      $.CreatePanel('Label', row, '', {
        text: setting.label,
        style: 'font-size:16px; color:#cccccc; vertical-align:center; width:fill-parent-flow(1);'
      });
      var button = $.CreatePanel('Button', row, '', {
        style: 'width:70px; height:26px; border:1px solid #444444; border-radius:3px; vertical-align:center; horizontal-align:right;'
      });
      $.CreatePanel('Label', button, '', {
        text: setting.value ? 'ON' : 'OFF',
        style: 'font-size:13px; font-weight:bold; horizontal-align:center; vertical-align:center;'
      });
      toggleStyle(button, setting.value);
      button.SetPanelEvent('onactivate', function () {
        setting.value = !setting.value;
        button.Children()[0].text = setting.value ? 'ON' : 'OFF';
        toggleStyle(button, setting.value);
        emit(setting.key, setting.value ? '1' : '0');
      });
    };

    var addChoice = function (parent, setting) {
      var row = $.CreatePanel('Panel', parent, '', {
        style: 'width:100%; height:44px; flow-children:right; margin-top:4px; border-top:1px solid #2a3947;'
      });
      $.CreatePanel('Label', row, '', {
        text: setting.label,
        style: 'font-size:16px; color:#cccccc; vertical-align:center; width:fill-parent-flow(1);'
      });
      var selected = 0;
      for (var i = 0; i < setting.options.length; ++i) {
        if (setting.options[i].value === setting.value) { selected = i; break; }
      }
      var button = $.CreatePanel('Button', row, '', {
        style: 'width:210px; height:28px; background-color:#1e2d3d; border:1px solid #444444; border-radius:3px; vertical-align:center;'
      });
      $.CreatePanel('Label', button, '', {
        text: setting.options[selected].label,
        style: 'font-size:14px; color:#cccccc; horizontal-align:center; vertical-align:center;'
      });
      button.SetPanelEvent('onactivate', function () {
        selected = (selected + 1) % setting.options.length;
        setting.value = setting.options[selected].value;
        button.Children()[0].text = setting.options[selected].label;
        emit(setting.key, setting.value);
      });
    };

    var addNumber = function (parent, setting) {
      var row = $.CreatePanel('Panel', parent, '', {
        style: 'width:100%; height:48px; flow-children:right; margin-top:4px; border-top:1px solid #2a3947;'
      });
      $.CreatePanel('Label', row, '', {
        text: setting.label,
        style: 'font-size:16px; color:#cccccc; vertical-align:center; width:fill-parent-flow(1);'
      });
      var wrap = $.CreatePanel('Panel', row, '', {
        style: 'width:330px; height:30px; flow-children:right; vertical-align:center;'
      });
      var slider = $.CreatePanel('Slider', wrap, '', {
        class: 'HorizontalSlider',
        direction: 'horizontal',
        style: 'width:220px; vertical-align:center;'
      });
      slider.min = setting.min;
      slider.max = setting.max;
      slider.increment = setting.step;
      slider.value = setting.value;
      var valueLabel = $.CreatePanel('Label', wrap, '', {
        text: fmtNumber(setting.value, setting),
        style: 'width:92px; text-align:right; font-size:15px; color:#cccccc; vertical-align:center;'
      });
      slider.SetPanelEvent('onvaluechanged', function () {
        var value = Math.round(slider.value / setting.step) * setting.step;
        valueLabel.text = fmtNumber(value, setting);
        emit(setting.key, setting.decimals === 0 ? String(Math.round(value)) : value.toFixed(setting.decimals));
      });
    };

    data.forEach(function (tab, tabIndex) {
      var button = $.CreatePanel('Button', tabs, 'VK_Tab_' + tab.id, {
        style: 'width:100%; height:46px; background-color:#00000000; border:1px solid #00000000; border-radius:3px; margin-bottom:6px; flow-children:right;'
      });
      var dot = $.CreatePanel('Panel', button, '', {
        hittest: false,
        style: 'width:3px; height:18px; border-radius:1px; background-color:#00000000; vertical-align:center; margin-left:10px;'
      });
      var label = $.CreatePanel('Label', button, '', {
        text: tab.label,
        style: 'font-size:16px; color:#828d99; vertical-align:center; margin-left:10px;'
      });
      button.SetPanelEvent('onactivate', function () { showPage(tabIndex); });
      button.SetPanelEvent('onmouseover', function () {
        if (activeTab !== tabIndex) button.style.backgroundColor = '#1e2d3d';
      });
      button.SetPanelEvent('onmouseout', function () {
        if (activeTab !== tabIndex) button.style.backgroundColor = '#00000000';
      });
      tabButtons.push(button);
      tabDots.push(dot);
      tabLabels.push(label);

      var page = $.CreatePanel('Panel', pagesRoot, 'VK_Page_' + tab.id, {
        style: 'width:100%; height:fit-children; flow-children:down;'
      });
      $.CreatePanel('Label', page, '', {
        text: tab.label,
        style: 'font-size:28px; font-weight:bold; color:#cccccc; letter-spacing:1px; margin-bottom:14px;'
      });
      tab.modules.forEach(function (module) {
        var card = $.CreatePanel('Panel', page, '', {
          style: 'width:100%; height:fit-children; background-color:#1e2d3d; border:1px solid #44444499; border-radius:3px; flow-children:down; padding:15px 17px; margin-bottom:12px;'
        });
        var top = $.CreatePanel('Panel', card, '', {
          style: 'width:100%; height:34px; flow-children:right;'
        });
        $.CreatePanel('Label', top, '', {
          text: module.name,
          style: 'font-size:19px; font-weight:bold; color:#cccccc; vertical-align:center;'
        });
        $.CreatePanel('Label', top, '', {
          text: module.desc,
          style: 'font-size:12px; color:#828d99; vertical-align:center; margin-left:12px;'
        });
        $.CreatePanel('Panel', top, '', { style: 'width:fill-parent-flow(1); height:1px;' });
        var toggle = $.CreatePanel('Button', top, '', {
          style: 'width:70px; height:26px; border:1px solid #444444; border-radius:3px; vertical-align:center; horizontal-align:right;'
        });
        $.CreatePanel('Label', toggle, '', {
          text: module.on ? 'ON' : 'OFF',
          style: 'font-size:13px; font-weight:bold; horizontal-align:center; vertical-align:center;'
        });
        toggleStyle(toggle, module.on);
        toggle.SetPanelEvent('onactivate', function () {
          module.on = !module.on;
          toggle.Children()[0].text = module.on ? 'ON' : 'OFF';
          toggleStyle(toggle, module.on);
          emit(module.key, module.on ? '1' : '0');
        });

        module.settings.forEach(function (setting) {
          if (setting.kind === 'flag') addFlag(card, setting);
          else if (setting.kind === 'choice') addChoice(card, setting);
          else addNumber(card, setting);
        });
      });
      pages.push(page);
    });

    showPage(0);

  }
  context.SetAttributeString('vk_ready', '1');
})();"##;

pub fn create_script(config: &Config, role: &str) -> String {
    let data = menu_data(config);
    CREATE_TEMPLATE
        .replace("__ROLE__", role)
        .replace("__DATA__", &data)
}

fn menu_data(config: &Config) -> String {
    let mut tabs = Vec::new();

    let bomb = vec![
        module_js(
            "bomb_timer",
            "Bomb Timer",
            "Bomb explosion countdown",
            "bomb_timer.enabled",
            config.bomb_timer_enabled,
            vec![flag_js(
                "Defuse Countdown",
                "bomb_timer.show_defuse_countdown",
                config.bomb_timer_show_defuse_countdown,
            )],
        ),
        module_js(
            "plant_alert",
            "Plant Alert",
            "Bomb plant timer",
            "bomb_plant_alert.enabled",
            config.bomb_plant_alert_enabled,
            Vec::new(),
        ),
    ];
    tabs.push(tab_js("bomb", "Bomb", bomb));

    let esp = vec![
        module_js(
            "esp",
            "Player ESP",
            "Player boxes and health",
            "esp.enabled",
            config.esp_enabled,
            Vec::new(),
        ),
        chams_module(config),
    ];
    tabs.push(tab_js("esp", "ESP", esp));

    let world = vec![module_js(
        "night_mode",
        "Night Mode",
        "Night sky, sun, fog and map lights",
        "night_mode.enabled",
        config.night_mode.enabled,
        vec![
            number_js(
                "Brightness",
                "night_mode.brightness",
                config.night_mode.brightness,
                0.01,
                1.0,
                0.01,
                2,
                "",
            ),
            number_js(
                "Compensation",
                "night_mode.compensation",
                config.night_mode.compensation,
                -2.0,
                2.0,
                0.05,
                2,
                "",
            ),
            flag_js(
                "Post-processing (exposure)",
                "night_mode.post_processing",
                config.night_mode.post_processing,
            ),
            flag_js("Night sky", "night_mode.sky", config.night_mode.sky),
            flag_js(
                "Dim map lights",
                "night_mode.lights",
                config.night_mode.lights,
            ),
            flag_js(
                "Dim world lighting",
                "night_mode.world_light",
                config.night_mode.world_light,
            ),
        ],
    )];
    tabs.push(tab_js("world", "World", world));

    let hud = vec![
        module_js(
            "game_info",
            "Game Info",
            "Ping, FPS, CPU, GPU and memory",
            "game_info.enabled",
            config.game_info_enabled,
            Vec::new(),
        ),
        module_js(
            "spectator_list",
            "Spectator List",
            "Players currently spectating you",
            "spectator_list.enabled",
            config.spectator_list_enabled,
            Vec::new(),
        ),
        module_js(
            "fov_circle",
            "FOV Circle",
            "Aimbot FOV circle",
            "aimbot.fov_circle",
            config.aimbot.fov_circle,
            Vec::new(),
        ),
        module_js(
            "debug",
            "Debug",
            "On-screen debug info",
            "debug.enabled",
            config.debug_enabled,
            Vec::new(),
        ),
    ];
    tabs.push(tab_js("hud", "HUD", hud));

    let misc = vec![
        module_js(
            "auto_bhop",
            "Auto Bhop",
            "Hold Space to spam bunny hops",
            "misc.auto_bhop",
            config.auto_bhop_enabled,
            Vec::new(),
        ),
        module_js(
            "grenade_predict",
            "Grenade Predict",
            "Grenade trajectory, landing icon and fuse timer",
            "grenade_predict.enabled",
            config.grenade_predict_enabled,
            Vec::new(),
        ),
    ];
    tabs.push(tab_js("misc", "Misc", misc));

    let aimbot = module_js(
        "aimbot",
        "Aimbot",
        "Aim by writing view angles directly",
        "aimbot.enabled",
        config.aimbot_enabled,
        vec![
            choice_js(
                "Keybind",
                "aimbot.hotkey",
                &config.aimbot.hotkey.as_string(),
                HOTKEYS,
            ),
            choice_js(
                "Activation",
                "aimbot.mode",
                config.aimbot.mode.as_str(),
                KEY_MODES,
            ),
            choice_js(
                "Targeting",
                "aimbot.targeting_mode",
                config.aimbot.targeting_mode.as_str(),
                TARGETING_MODES,
            ),
            flag_js(
                "Friendlies",
                "aimbot.target_friendlies",
                config.aimbot.target_friendlies,
            ),
            flag_js(
                "Flash Check",
                "aimbot.flash_check",
                config.aimbot.flash_check,
            ),
            flag_js(
                "Wall Check",
                "aimbot.visibility_check",
                config.aimbot.visibility_check,
            ),
            number_js(
                "FOV",
                "aimbot.fov",
                config.aimbot.fov,
                0.0,
                180.0,
                0.1,
                1,
                "°",
            ),
            number_js(
                "Smooth",
                "aimbot.smooth",
                config.aimbot.smooth,
                0.0,
                19.0,
                0.1,
                1,
                "",
            ),
            number_js(
                "Inertia",
                "aimbot.inertia",
                config.aimbot.inertia,
                0.0,
                1.0,
                0.01,
                2,
                "",
            ),
            number_js(
                "Pitch Scale",
                "aimbot.pitch_scale",
                config.aimbot.pitch_scale,
                0.0,
                2.0,
                0.01,
                2,
                "x",
            ),
            number_js(
                "Yaw Scale",
                "aimbot.yaw_scale",
                config.aimbot.yaw_scale,
                0.0,
                2.0,
                0.01,
                2,
                "x",
            ),
            number_js(
                "Prediction",
                "aimbot.prediction_time",
                config.aimbot.prediction_time,
                0.0,
                0.25,
                0.001,
                3,
                "s",
            ),
            number_js(
                "Start Bullet",
                "aimbot.start_bullet",
                config.aimbot.start_bullet as f32,
                0.0,
                20.0,
                1.0,
                0,
                "",
            ),
        ],
    );

    let triggerbot = module_js(
        "triggerbot",
        "Triggerbot",
        "Shoot the target under the crosshair",
        "triggerbot.enabled",
        config.triggerbot.enabled,
        vec![
            choice_js(
                "Keybind",
                "triggerbot.hotkey",
                &config.triggerbot.hotkey.as_string(),
                HOTKEYS,
            ),
            choice_js(
                "Activation",
                "triggerbot.mode",
                config.triggerbot.mode.as_str(),
                KEY_MODES,
            ),
            choice_js(
                "Head Mode",
                "triggerbot.head_mode",
                config.triggerbot.head_mode.as_str(),
                HEAD_MODES,
            ),
            flag_js(
                "Micro Adjust",
                "triggerbot.micro_adjust",
                config.triggerbot.micro_adjust,
            ),
            number_js(
                "Micro Smooth",
                "triggerbot.micro_adjust_smooth",
                config.triggerbot.micro_adjust_smooth,
                0.0,
                19.0,
                0.1,
                2,
                "",
            ),
            number_js(
                "Micro FOV",
                "triggerbot.micro_adjust_fov",
                config.triggerbot.micro_adjust_fov,
                0.0,
                30.0,
                0.1,
                1,
                "",
            ),
            flag_js(
                "Friendlies",
                "triggerbot.target_friendlies",
                config.triggerbot.target_friendlies,
            ),
            flag_js(
                "Flash Check",
                "triggerbot.flash_check",
                config.triggerbot.flash_check,
            ),
            flag_js(
                "Scope Check",
                "triggerbot.scope_check",
                config.triggerbot.scope_check,
            ),
            flag_js(
                "Velocity Check",
                "triggerbot.velocity_check",
                config.triggerbot.velocity_check,
            ),
            number_js(
                "Delay Min",
                "triggerbot.delay_min_ms",
                config.triggerbot.delay_min_ms as f32,
                0.0,
                5000.0,
                10.0,
                0,
                "ms",
            ),
            number_js(
                "Delay Max",
                "triggerbot.delay_max_ms",
                config.triggerbot.delay_max_ms as f32,
                0.0,
                5000.0,
                10.0,
                0,
                "ms",
            ),
            number_js(
                "Shot Duration",
                "triggerbot.shot_duration_ms",
                config.triggerbot.shot_duration_ms as f32,
                0.0,
                5000.0,
                10.0,
                0,
                "ms",
            ),
            choice_js(
                "After Shot",
                "triggerbot.after_shot_mode",
                config.triggerbot.after_shot_mode.as_str(),
                AFTER_SHOT_MODES,
            ),
            number_js(
                "After Shot Delay",
                "triggerbot.after_shot_delay_ms",
                config.triggerbot.after_shot_delay_ms as f32,
                0.0,
                5000.0,
                10.0,
                0,
                "ms",
            ),
        ],
    );

    let rcs = module_js(
        "rcs",
        "RCS",
        "Recoil compensation by writing view angles",
        "rcs.enabled",
        config.rcs.enabled,
        vec![
            number_js(
                "Pitch Strength",
                "rcs.strength_pitch",
                config.rcs.strength_pitch,
                0.0,
                1.0,
                0.01,
                2,
                "",
            ),
            number_js(
                "Yaw Strength",
                "rcs.strength_yaw",
                config.rcs.strength_yaw,
                0.0,
                1.0,
                0.01,
                2,
                "",
            ),
            number_js(
                "Acceleration",
                "rcs.acceleration",
                config.rcs.acceleration,
                0.0,
                2.0,
                0.01,
                2,
                "x",
            ),
            number_js(
                "Accel Pitch",
                "rcs.accel_pitch",
                config.rcs.accel_pitch,
                0.05,
                4.0,
                0.05,
                2,
                "x",
            ),
            number_js(
                "Accel Yaw",
                "rcs.accel_yaw",
                config.rcs.accel_yaw,
                0.05,
                4.0,
                0.05,
                2,
                "x",
            ),
        ],
    );

    tabs.push(tab_js("combat", "Combat", vec![aimbot, triggerbot, rcs]));

    format!("[{}]", tabs.join(","))
}

fn tab_js(id: &str, label: &str, modules: Vec<String>) -> String {
    format!(
        "{{id:{},label:{},modules:[{}]}}",
        js_str(id),
        js_str(label),
        modules.join(",")
    )
}

fn module_js(
    id: &str,
    name: &str,
    description: &str,
    key: &str,
    on: bool,
    settings: Vec<String>,
) -> String {
    format!(
        "{{id:{},name:{},desc:{},key:{},on:{},settings:[{}]}}",
        js_str(id),
        js_str(name),
        js_str(description),
        js_str(key),
        on,
        settings.join(",")
    )
}

fn flag_js(label: &str, key: &str, value: bool) -> String {
    format!(
        "{{kind:'flag',label:{},key:{},value:{}}}",
        js_str(label),
        js_str(key),
        value
    )
}

fn choice_js(label: &str, key: &str, value: &str, options: &[(&str, &str)]) -> String {
    let options = options
        .iter()
        .map(|(value, label)| format!("{{value:{},label:{}}}", js_str(value), js_str(label)))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "{{kind:'choice',label:{},key:{},value:{},options:[{}]}}",
        js_str(label),
        js_str(key),
        js_str(value),
        options
    )
}

#[allow(clippy::too_many_arguments)]
fn number_js(
    label: &str,
    key: &str,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    decimals: u32,
    suffix: &str,
) -> String {
    format!(
        "{{kind:'number',label:{},key:{},value:{},min:{},max:{},step:{},decimals:{},suffix:{}}}",
        js_str(label),
        js_str(key),
        number(value),
        number(min),
        number(max),
        number(step),
        decimals,
        js_str(suffix)
    )
}

fn number(value: f32) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        "0".to_owned()
    }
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

fn chams_module(config: &Config) -> String {
    let settings = &config.chams;
    module_js(
        "chams",
        "Chams",
        "Player model tint and outline through walls",
        "chams.enabled",
        settings.enabled,
        vec![
            flag_js("Only enemies", "chams.only_enemies", settings.only_enemies),
            flag_js("Visible model", "chams.visible", settings.visible),
            flag_js(
                "Invisible (through walls)",
                "chams.invisible",
                settings.invisible,
            ),
            choice_js(
                "Color mode",
                "chams.color_mode",
                settings.color_mode.as_str(),
                COLOR_MODES,
            ),
            choice_js(
                "Style",
                "chams.style",
                settings.style.as_str(),
                CHAMS_STYLES,
            ),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_contains_every_tab_and_escapes_quotes() {
        let script = create_script(&Config::default(), "Hud");
        for tab in ["Bomb", "ESP", "World", "HUD", "Misc", "Combat"] {
            assert!(script.contains(tab), "missing tab {tab}");
        }
        assert!(script.contains("VK_MENU_ROOT"));
        assert!(!script.contains("key_escape"));
        assert!(script.contains("SetInputFocus"));
        assert!(script.contains("DropInputFocus"));
        assert!(script.contains("GetGlobalObject"));
        assert!(script.contains("AddDenyInputFlagsToGame"));
        assert!(script.contains("vk_ready"));
        assert!(!script.contains("\\'\\'"));
    }

    #[test]
    fn each_host_gets_its_own_role_and_toggle() {
        let hud = create_script(&Config::default(), "Hud");
        let main = create_script(&Config::default(), "Main");
        assert!(hud.contains("var role = 'Hud'"));
        assert!(main.contains("var role = 'Main'"));
        assert!(!hud.contains("$('#' + name)"));
        assert!(action_script("Hud", "Show").contains("vkShowHud"));
        assert!(action_script("Main", "Hide").contains("vkHideMain"));
    }

    #[test]
    fn every_menu_key_is_a_real_config_key() {
        let config = Config::default();
        let data = menu_data(&config);
        let mut keys = Vec::new();
        let mut rest = data.as_str();
        while let Some(index) = rest.find("key:'") {
            rest = &rest[index + 5..];
            let end = rest.find('\'').unwrap();
            keys.push(&rest[..end]);
        }
        assert!(!keys.is_empty());
        for key in keys {
            let mut copy = config.clone();
            assert!(
                copy.set_key(key, "1"),
                "menu key {key} is not accepted by Config::set_key"
            );
        }
    }
}
