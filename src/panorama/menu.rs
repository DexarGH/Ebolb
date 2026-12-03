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
pub fn create_script(config: &Config) -> String {
    let data = menu_data(config);
    format!(
        r##"(function(){{
  var data = {data};
  var context = $.GetContextPanel();
  var content = $('#JsMainMenuContent');
  if (!content) return;
  var root = $('#VibeKillMenuTab');
  if (!root) {{
    root = $.CreatePanel('Panel', content, 'VibeKillMenuTab', {{
      class: 'mainmenu-content__container',
      useglobalcontext: 'true',
      style: 'width:100%; height:100%; background-color:#0d0d14f7; flow-children:down;'
    }});
    root.visible = false;
    root.AddClass('mainmenu-content--hidden');

    var header = $.CreatePanel('Panel', root, 'VK_Header', {{
      style: 'width:100%; height:64px; flow-children:right; background-color:#17131f; padding-left:24px; padding-right:24px;'
    }});
    $.CreatePanel('Label', header, '', {{
      text: 'VibeKill',
      style: 'font-size:30px; font-weight:bold; color:#efe9ff; vertical-align:center; letter-spacing:1px;'
    }});
    $.CreatePanel('Label', header, '', {{
      text: 'PANORAMA',
      style: 'font-size:13px; color:#7f7891; vertical-align:center; margin-left:12px; letter-spacing:2px;'
    }});
    var headerSpacer = $.CreatePanel('Panel', header, '', {{ style: 'width:fill-parent-flow(1); height:1px;' }});
    var close = $.CreatePanel('Button', header, 'VK_Close', {{
      style: 'width:84px; height:30px; background-color:#241c33; border:1px solid #3a304d; border-radius:15px; vertical-align:center;'
    }});
    $.CreatePanel('Label', close, '', {{
      text: 'Close',
      style: 'font-size:15px; color:#cfc8dd; horizontal-align:center; vertical-align:center;'
    }});
    close.SetPanelEvent('onactivate', function () {{
      GameInterfaceAPI.ConsoleCommand('gameui_hide');
    }});

    var body = $.CreatePanel('Panel', root, 'VK_Body', {{
      style: 'width:100%; height:fill-parent-flow(1); flow-children:right;'
    }});
    var tabs = $.CreatePanel('Panel', body, 'VK_Tabs', {{
      style: 'width:220px; height:100%; background-color:#121019; flow-children:down; padding:16px 12px;'
    }});
    var content = $.CreatePanel('Panel', body, 'VK_Content', {{
      style: 'width:fill-parent-flow(1); height:100%; overflow:scroll; flow-children:down; padding:24px 28px;'
    }});

    var tabButtons = [];
    var pages = [];
    var showPage = function (index) {{
      for (var i = 0; i < pages.length; ++i) {{
        var active = i === index;
        pages[i].visible = active;
        tabButtons[i].style.backgroundColor = active ? '#261c3d' : '#00000000';
        tabButtons[i].style.borderColor = active ? '#6e55aa' : '#2a2438';
        tabButtons[i].Children()[0].style.color = active ? '#f0ebff' : '#918a9f';
      }}
    }};

    var emit = function (key, value) {{
      var old = context.GetAttributeString('vk_cmd', '');
      context.SetAttributeString('vk_cmd', old + key + '=' + value + '\n');
    }};

    var toggleStyle = function (button, on) {{
      button.style.backgroundColor = on ? '#342550' : '#221d2e';
      button.style.borderColor = on ? '#8063c4' : '#3a3248';
      button.Children()[0].style.color = on ? '#e7ddff' : '#8c859c';
    }};

    var fmtNumber = function (value, setting) {{
      if (setting.decimals === 0) return String(Math.round(value)) + setting.suffix;
      return Number(value).toFixed(setting.decimals) + setting.suffix;
    }};

    var addFlag = function (parent, setting) {{
      var row = $.CreatePanel('Panel', parent, '', {{
        style: 'width:100%; height:42px; flow-children:right; margin-top:6px; border-top:1px solid #241e32;'
      }});
      $.CreatePanel('Label', row, '', {{
        text: setting.label,
        style: 'font-size:16px; color:#c9c3d7; vertical-align:center; width:fill-parent-flow(1);'
      }});
      var button = $.CreatePanel('Button', row, '', {{
        style: 'width:72px; height:28px; border:1px solid #3a3248; border-radius:14px; vertical-align:center; horizontal-align:right;'
      }});
      $.CreatePanel('Label', button, '', {{
        text: setting.value ? 'ON' : 'OFF',
        style: 'font-size:14px; horizontal-align:center; vertical-align:center;'
      }});
      toggleStyle(button, setting.value);
      button.SetPanelEvent('onactivate', function () {{
        setting.value = !setting.value;
        button.Children()[0].text = setting.value ? 'ON' : 'OFF';
        toggleStyle(button, setting.value);
        emit(setting.key, setting.value ? '1' : '0');
      }});
    }};

    var addChoice = function (parent, setting) {{
      var row = $.CreatePanel('Panel', parent, '', {{
        style: 'width:100%; height:42px; flow-children:right; margin-top:6px; border-top:1px solid #241e32;'
      }});
      $.CreatePanel('Label', row, '', {{
        text: setting.label,
        style: 'font-size:16px; color:#c9c3d7; vertical-align:center; width:fill-parent-flow(1);'
      }});
      var selected = 0;
      for (var i = 0; i < setting.options.length; ++i) {{
        if (setting.options[i].value === setting.value) {{ selected = i; break; }}
      }}
      var button = $.CreatePanel('Button', row, '', {{
        style: 'width:210px; height:28px; background-color:#221d2e; border:1px solid #3a3248; border-radius:7px; vertical-align:center;'
      }});
      $.CreatePanel('Label', button, '', {{
        text: setting.options[selected].label,
        style: 'font-size:14px; color:#d7d0e6; horizontal-align:center; vertical-align:center;'
      }});
      button.SetPanelEvent('onactivate', function () {{
        selected = (selected + 1) % setting.options.length;
        setting.value = setting.options[selected].value;
        button.Children()[0].text = setting.options[selected].label;
        emit(setting.key, setting.value);
      }});
    }};

    var addNumber = function (parent, setting) {{
      var row = $.CreatePanel('Panel', parent, '', {{
        style: 'width:100%; height:46px; flow-children:right; margin-top:6px; border-top:1px solid #241e32;'
      }});
      $.CreatePanel('Label', row, '', {{
        text: setting.label,
        style: 'font-size:16px; color:#c9c3d7; vertical-align:center; width:fill-parent-flow(1);'
      }});
      var wrap = $.CreatePanel('Panel', row, '', {{
        style: 'width:330px; height:30px; flow-children:right; vertical-align:center;'
      }});
      var slider = $.CreatePanel('Slider', wrap, '', {{
        class: 'HorizontalSlider',
        direction: 'horizontal',
        style: 'width:220px; vertical-align:center;'
      }});
      slider.min = setting.min;
      slider.max = setting.max;
      slider.increment = setting.step;
      slider.value = setting.value;
      var valueLabel = $.CreatePanel('Label', wrap, '', {{
        text: fmtNumber(setting.value, setting),
        style: 'width:92px; text-align:right; font-size:15px; color:#d4cde2; vertical-align:center;'
      }});
      slider.SetPanelEvent('onvaluechanged', function () {{
        var value = Math.round(slider.value / setting.step) * setting.step;
        valueLabel.text = fmtNumber(value, setting);
        emit(setting.key, setting.decimals === 0 ? String(Math.round(value)) : value.toFixed(setting.decimals));
      }});
    }};

    data.forEach(function (tab, tabIndex) {{
      var button = $.CreatePanel('Button', tabs, 'VK_Tab_' + tab.id, {{
        style: 'width:100%; height:44px; background-color:#00000000; border:1px solid #2a2438; border-radius:8px; margin-bottom:8px;'
      }});
      $.CreatePanel('Label', button, '', {{
        text: tab.label,
        style: 'font-size:17px; color:#918a9f; horizontal-align:center; vertical-align:center;'
      }});
      button.SetPanelEvent('onactivate', function () {{ showPage(tabIndex); }});
      tabButtons.push(button);

      var page = $.CreatePanel('Panel', content, 'VK_Page_' + tab.id, {{
        style: 'width:100%; height:fit-children; flow-children:down;'
      }});
      $.CreatePanel('Label', page, '', {{
        text: tab.label,
        style: 'font-size:30px; font-weight:bold; color:#efe9ff; margin-bottom:18px;'
      }});
      tab.modules.forEach(function (module) {{
        var card = $.CreatePanel('Panel', page, '', {{
          style: 'width:100%; height:fit-children; background-color:#16131e; border:1px solid #2a2438; border-radius:12px; flow-children:down; padding:14px 16px; margin-bottom:12px;'
        }});
        var top = $.CreatePanel('Panel', card, '', {{
          style: 'width:100%; height:34px; flow-children:right;'
        }});
        $.CreatePanel('Label', top, '', {{
          text: module.name,
          style: 'font-size:20px; font-weight:bold; color:#f1ecff; vertical-align:center;'
        }});
        $.CreatePanel('Label', top, '', {{
          text: module.desc,
          style: 'font-size:13px; color:#80798e; vertical-align:center; margin-left:12px;'
        }});
        $.CreatePanel('Panel', top, '', {{ style: 'width:fill-parent-flow(1); height:1px;' }});
        var toggle = $.CreatePanel('Button', top, '', {{
          style: 'width:72px; height:28px; border:1px solid #3a3248; border-radius:14px; vertical-align:center; horizontal-align:right;'
        }});
        $.CreatePanel('Label', toggle, '', {{
          text: module.on ? 'ON' : 'OFF',
          style: 'font-size:14px; horizontal-align:center; vertical-align:center;'
        }});
        toggleStyle(toggle, module.on);
        toggle.SetPanelEvent('onactivate', function () {{
          module.on = !module.on;
          toggle.Children()[0].text = module.on ? 'ON' : 'OFF';
          toggleStyle(toggle, module.on);
          emit(module.key, module.on ? '1' : '0');
        }});

        module.settings.forEach(function (setting) {{
          if (setting.kind === 'flag') addFlag(card, setting);
          else if (setting.kind === 'choice') addChoice(card, setting);
          else addNumber(card, setting);
        }});
      }});
      pages.push(page);
    }});

    showPage(0);
  }}
  context.SetAttributeString('vk_ready', '1');
}})();"##,
        data = data
    )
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
