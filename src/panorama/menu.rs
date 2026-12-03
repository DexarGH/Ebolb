//! Panorama menu generated from the live [`Config`].
//!
//! The Rust side owns the control list so the Panorama menu stays one-to-one
//! with the X11 fallback: every widget writes a real config key. The injected
//! script only draws; commands travel back through the `vk_cmd` attribute on
//! the main-menu panel, which the game thread polls.

use crate::config::{Config, GlowSettings};

const KEY_MODES: &[(&str, &str)] = &[("hold", "Hold"), ("toggle", "Toggle")];
const TARGETING_MODES: &[(&str, &str)] = &[("fov", "FOV"), ("distance", "Distance")];
const COLOR_MODES: &[(&str, &str)] = &[
    ("player_or_team", "Player / Team"),
    ("team", "Team"),
    ("health", "Health"),
    ("enemy_ally", "Enemy / Ally"),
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

/// Builds the one-shot script that creates the menu and its initial values.
const CREATE_TEMPLATE: &str = r##"(function(){
  var data = __DATA__;
  var context = $.GetContextPanel();
  var content = $('#JsMainMenuContent');
  if (!content) return;
  var root = context.FindChildTraverse('VibeKillMenuTab');
  if (root && !root.FindChildTraverse('VK_Window')) {
    root.DeleteAsync(0);
    root = null;
  }
  if (!root) {
    root = $.CreatePanel('Panel', content, 'VibeKillMenuTab', {
      hittest: true,
      style: 'width:100%; height:100%; flow-children:none;'
    });
    root.visible = false;
    root.AddClass('mainmenu-content--hidden');

    $.CreatePanel('Panel', root, 'VK_Dim', {
      hittest: true,
      style: 'width:100%; height:100%; background-color:#03030870;'
    });

    var win = $.CreatePanel('Panel', root, 'VK_Window', {
      hittest: true,
      style: 'width:960px; height:620px; horizontal-align:center; vertical-align:center; flow-children:down;' +
        'background-color:#090910f2, gradient( linear, 0% 0%, 100% 100%, from( #1a1430eb ), color-stop( 0.52, #0b0a12f5 ), to( #05050bf8 ) );' +
        'border:1px solid #4a3f6f; border-radius:12px; box-shadow:#000000d9 0px 24px 70px 0px;'
    });

    var accent = $.CreatePanel('Panel', win, 'VK_Accent', {
      hittest: false,
      style: 'width:100%; height:2px; background-color:#00000000, gradient( linear, 0% 0%, 100% 0%, from( #8b5cf600 ), color-stop( 0.5, #b79affff ), to( #5ad1ff00 ) ); opacity:0.85;'
    });

    var header = $.CreatePanel('Panel', win, 'VK_Header', {
      style: 'width:100%; height:72px; flow-children:right; padding-left:26px; padding-right:18px;'
    });
    var brand = $.CreatePanel('Panel', header, '', {
      style: 'width:fill-parent-flow(1); height:100%; flow-children:down; vertical-align:center;'
    });
    $.CreatePanel('Label', brand, '', {
      text: 'VIBEKILL',
      style: 'font-size:26px; font-weight:bold; color:#f4efff; letter-spacing:3px; margin-top:15px;'
    });
    $.CreatePanel('Label', brand, '', {
      text: 'PANORAMA / INTERNAL',
      style: 'font-size:11px; color:#8c83a6; letter-spacing:2px; margin-top:2px;'
    });
    $.CreatePanel('Label', header, '', {
      text: 'CS2',
      style: 'font-size:11px; color:#b3a4dd; background-color:#ffffff0a; border:1px solid #ffffff16; border-radius:9px; padding:4px 10px; margin-right:10px; vertical-align:center; letter-spacing:1px;'
    });
    var close = $.CreatePanel('Button', header, 'VK_Close', {
      style: 'width:32px; height:32px; background-color:#ffffff08; border:1px solid #ffffff16; border-radius:8px; vertical-align:center;'
    });
    $.CreatePanel('Label', close, '', {
      text: 'X',
      style: 'font-size:14px; color:#cfc5e8; horizontal-align:center; vertical-align:center;'
    });
    close.SetPanelEvent('onactivate', function () {
      GameInterfaceAPI.ConsoleCommand('gameui_hide');
    });
    close.SetPanelEvent('onmouseover', function () {
      close.style.backgroundColor = '#ff5a5a22';
      close.style.borderColor = '#ff8a8a55';
    });
    close.SetPanelEvent('onmouseout', function () {
      close.style.backgroundColor = '#ffffff08';
      close.style.borderColor = '#ffffff16';
    });

    var body = $.CreatePanel('Panel', win, 'VK_Body', {
      style: 'width:100%; height:fill-parent-flow(1); flow-children:right;'
    });
    var tabs = $.CreatePanel('Panel', body, 'VK_Tabs', {
      style: 'width:206px; height:100%; padding:16px 12px; flow-children:down; background-color:#ffffff05; border-right:1px solid #ffffff0d;'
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
        tabButtons[i].style.backgroundColor = active ? '#ffffff0a' : '#00000000';
        tabButtons[i].style.borderColor = active ? '#8b5cf63d' : '#00000000';
        tabDots[i].style.backgroundColor = active ? '#b79aff' : '#00000000';
        tabLabels[i].style.color = active ? '#f1ecff' : '#8c83a6';
      }
    };

    var emit = function (key, value) {
      var old = context.GetAttributeString('vk_cmd', '');
      context.SetAttributeString('vk_cmd', old + key + '=' + value + '\n');
    };

    var toggleStyle = function (button, on) {
      button.style.backgroundColor = on ? '#8b5cf6b8' : '#ffffff0a';
      button.style.borderColor = on ? '#c0a9ff' : '#ffffff18';
      button.Children()[0].style.color = on ? '#0b0716' : '#8c83a6';
    };

    var fmtNumber = function (value, setting) {
      if (setting.decimals === 0) return String(Math.round(value)) + setting.suffix;
      return Number(value).toFixed(setting.decimals) + setting.suffix;
    };

    var addFlag = function (parent, setting) {
      var row = $.CreatePanel('Panel', parent, '', {
        style: 'width:100%; height:44px; flow-children:right; margin-top:4px; border-top:1px solid #ffffff0a;'
      });
      $.CreatePanel('Label', row, '', {
        text: setting.label,
        style: 'font-size:16px; color:#c9c3d7; vertical-align:center; width:fill-parent-flow(1);'
      });
      var button = $.CreatePanel('Button', row, '', {
        style: 'width:70px; height:26px; border:1px solid #ffffff18; border-radius:13px; vertical-align:center; horizontal-align:right;'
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
        style: 'width:100%; height:44px; flow-children:right; margin-top:4px; border-top:1px solid #ffffff0a;'
      });
      $.CreatePanel('Label', row, '', {
        text: setting.label,
        style: 'font-size:16px; color:#c9c3d7; vertical-align:center; width:fill-parent-flow(1);'
      });
      var selected = 0;
      for (var i = 0; i < setting.options.length; ++i) {
        if (setting.options[i].value === setting.value) { selected = i; break; }
      }
      var button = $.CreatePanel('Button', row, '', {
        style: 'width:210px; height:28px; background-color:#ffffff0a; border:1px solid #ffffff16; border-radius:7px; vertical-align:center;'
      });
      $.CreatePanel('Label', button, '', {
        text: setting.options[selected].label,
        style: 'font-size:14px; color:#d7d0e6; horizontal-align:center; vertical-align:center;'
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
        style: 'width:100%; height:48px; flow-children:right; margin-top:4px; border-top:1px solid #ffffff0a;'
      });
      $.CreatePanel('Label', row, '', {
        text: setting.label,
        style: 'font-size:16px; color:#c9c3d7; vertical-align:center; width:fill-parent-flow(1);'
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
        style: 'width:92px; text-align:right; font-size:15px; color:#d4cde2; vertical-align:center;'
      });
      slider.SetPanelEvent('onvaluechanged', function () {
        var value = Math.round(slider.value / setting.step) * setting.step;
        valueLabel.text = fmtNumber(value, setting);
        emit(setting.key, setting.decimals === 0 ? String(Math.round(value)) : value.toFixed(setting.decimals));
      });
    };

    data.forEach(function (tab, tabIndex) {
      var button = $.CreatePanel('Button', tabs, 'VK_Tab_' + tab.id, {
        style: 'width:100%; height:46px; background-color:#00000000; border:1px solid #00000000; border-radius:8px; margin-bottom:6px; flow-children:right;'
      });
      var dot = $.CreatePanel('Panel', button, '', {
        hittest: false,
        style: 'width:3px; height:18px; border-radius:2px; background-color:#00000000; vertical-align:center; margin-left:10px;'
      });
      var label = $.CreatePanel('Label', button, '', {
        text: tab.label,
        style: 'font-size:16px; color:#8c83a6; vertical-align:center; margin-left:10px;'
      });
      button.SetPanelEvent('onactivate', function () { showPage(tabIndex); });
      button.SetPanelEvent('onmouseover', function () {
        if (activeTab !== tabIndex) button.style.backgroundColor = '#ffffff06';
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
        style: 'font-size:28px; font-weight:bold; color:#f4efff; letter-spacing:1px; margin-bottom:14px;'
      });
      tab.modules.forEach(function (module) {
        var card = $.CreatePanel('Panel', page, '', {
          style: 'width:100%; height:fit-children; background-color:#ffffff06; border:1px solid #ffffff10; border-radius:10px; flow-children:down; padding:15px 17px; margin-bottom:12px; box-shadow: inset #ffffff08 0px 0px 1px 0px;'
        });
        var top = $.CreatePanel('Panel', card, '', {
          style: 'width:100%; height:34px; flow-children:right;'
        });
        $.CreatePanel('Label', top, '', {
          text: module.name,
          style: 'font-size:19px; font-weight:bold; color:#f1ecff; vertical-align:center;'
        });
        $.CreatePanel('Label', top, '', {
          text: module.desc,
          style: 'font-size:12px; color:#7f7794; vertical-align:center; margin-left:12px;'
        });
        $.CreatePanel('Panel', top, '', { style: 'width:fill-parent-flow(1); height:1px;' });
        var toggle = $.CreatePanel('Button', top, '', {
          style: 'width:70px; height:26px; border:1px solid #ffffff18; border-radius:13px; vertical-align:center; horizontal-align:right;'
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

    var pulseT = 0;
    var pulse = function () {
      if (!accent.IsValid || !accent.IsValid()) return;
      pulseT += 0.08;
      accent.style.opacity = 0.55 + 0.4 * Math.sin(pulseT);
      $.Schedule(0.08, pulse);
    };
    pulse();
  }
  context.SetAttributeString('vk_ready', '1');
})();"##;

pub fn create_script(config: &Config) -> String {
    let data = menu_data(config);
    CREATE_TEMPLATE.replace("__DATA__", &data)
}

fn menu_data(config: &Config) -> String {
    let mut tabs = Vec::new();

    let bomb = vec![
        module_js(
            "bomb_timer",
            "Bomb Timer",
            "Обратный отсчёт до взрыва",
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
            "Таймер постановки бомбы",
            "bomb_plant_alert.enabled",
            config.bomb_plant_alert_enabled,
            Vec::new(),
        ),
    ];
    tabs.push(tab_js("bomb", "Бомба", bomb));

    let esp = vec![
        module_js(
            "esp",
            "Player ESP",
            "Метка и здоровье игроков",
            "esp.enabled",
            config.esp_enabled,
            Vec::new(),
        ),
        glow_module(
            "model_glow",
            "Model Glow",
            "Подсветка моделей игроков",
            "glow.model",
            &config.model_glow,
        ),
        glow_module(
            "outline_glow",
            "Outline Glow",
            "Контур игроков через стены",
            "glow.outline",
            &config.outline_glow,
        ),
    ];
    tabs.push(tab_js("esp", "ESP", esp));

    let hud = vec![
        module_js(
            "fov_circle",
            "FOV Circle",
            "Круг FOV аимбота на экране",
            "aimbot.fov_circle",
            config.aimbot.fov_circle,
            Vec::new(),
        ),
        module_js(
            "debug",
            "Debug",
            "Отладочная информация на экране",
            "debug.enabled",
            config.debug_enabled,
            Vec::new(),
        ),
    ];
    tabs.push(tab_js("hud", "HUD", hud));

    let aimbot = module_js(
        "aimbot",
        "Aimbot",
        "Автонаведение по прямой записи углов",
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
        "Стрельба по цели под прицелом",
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
            flag_js(
                "Head Only",
                "triggerbot.head_only",
                config.triggerbot.head_only,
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
        ],
    );

    let rcs = module_js(
        "rcs",
        "RCS",
        "Компенсация отдачи записью углов",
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
                "Smooth",
                "rcs.smooth",
                config.rcs.smooth,
                1.0,
                20.0,
                0.1,
                2,
                "x",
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

fn glow_module(
    id: &str,
    name: &str,
    description: &str,
    prefix: &str,
    settings: &GlowSettings,
) -> String {
    let mut rows = Vec::new();
    rows.push(flag_js(
        "Только враги",
        &format!("{prefix}.only_enemies"),
        settings.only_enemies,
    ));
    rows.push(choice_js(
        "Режим цвета",
        &format!("{prefix}.player_color_mode"),
        settings.color_mode.as_str(),
        COLOR_MODES,
    ));
    for (label, key, value) in [
        (
            "Свой цвет: синий",
            "player_blue_hue",
            settings.player_blue_hue,
        ),
        (
            "Свой цвет: зелёный",
            "player_green_hue",
            settings.player_green_hue,
        ),
        (
            "Свой цвет: жёлтый",
            "player_yellow_hue",
            settings.player_yellow_hue,
        ),
        (
            "Свой цвет: оранжевый",
            "player_orange_hue",
            settings.player_orange_hue,
        ),
        (
            "Свой цвет: фиолетовый",
            "player_purple_hue",
            settings.player_purple_hue,
        ),
        ("T (террористы)", "team_t_hue", settings.team_t_hue),
        ("CT (спецназ)", "team_ct_hue", settings.team_ct_hue),
        ("Ниже 50 HP", "low_health_hue", settings.low_health_hue),
        ("Выше 50 HP", "high_health_hue", settings.high_health_hue),
        ("Свой", "ally_hue", settings.ally_hue),
        ("Враг", "enemy_hue", settings.enemy_hue),
    ] {
        rows.push(number_js(
            label,
            &format!("{prefix}.{key}"),
            value as f32,
            0.0,
            359.0,
            1.0,
            0,
            "°",
        ));
    }

    module_js(
        id,
        name,
        description,
        &format!("{prefix}.enabled"),
        settings.enabled,
        rows,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_contains_every_tab_and_escapes_quotes() {
        let script = create_script(&Config::default());
        for tab in ["Бомба", "ESP", "HUD", "Combat"] {
            assert!(script.contains(tab), "missing tab {tab}");
        }
        assert!(script.contains("VibeKillMenuTab"));
        assert!(script.contains("vk_ready"));
        assert!(!script.contains("\\'\\'"));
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
