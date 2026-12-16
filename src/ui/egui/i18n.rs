//! Menu translations.
//!
//! The menu is built from English label literals; every label is passed through
//! [`tr`] (or [`tr_owned`] for strings built at runtime) right before it is
//! painted. That keeps the layout code language-agnostic and makes adding a
//! language a single match arm.

use std::sync::atomic::{AtomicU8, Ordering};

use crate::config::UiLanguage;

static LANGUAGE: AtomicU8 = AtomicU8::new(0);

pub fn set_language(language: UiLanguage) {
    let value = match language {
        UiLanguage::English => 0,
        UiLanguage::Russian => 1,
    };
    LANGUAGE.store(value, Ordering::Relaxed);
}

pub fn language() -> UiLanguage {
    if LANGUAGE.load(Ordering::Relaxed) == 1 {
        UiLanguage::Russian
    } else {
        UiLanguage::English
    }
}

/// Translates a static menu label.
pub fn tr(text: &'static str) -> &'static str {
    if language() == UiLanguage::English {
        return text;
    }
    ru(text).unwrap_or(text)
}

/// Translates a label that was built at runtime (key names, dynamic values).
pub fn tr_owned(text: &str) -> String {
    if language() == UiLanguage::English {
        return text.to_owned();
    }
    ru(text)
        .map(str::to_owned)
        .unwrap_or_else(|| text.to_owned())
}

fn ru(text: &str) -> Option<&'static str> {
    Some(match text {
        // Sections
        "SECTIONS" => "РАЗДЕЛЫ",
        "ESP" => "ESP",
        "World" => "Мир",
        "HUD" => "HUD",
        "Combat" => "Бой",
        // Modules
        "Player ESP" => "ESP игроков",
        "Player boxes and health" => "Боксы и здоровье игроков",
        "Chams" => "Чамсы",
        "Player model tint and outline through walls" => {
            "Подсветка моделей игроков и контур сквозь стены"
        }
        "Night Mode" => "Ночной режим",
        "Dark world, dead sun, night sky" => "Тёмный мир, погасшее солнце, ночное небо",
        "Impact changer" => "Изменение эффектов",
        "Recolor shots, explosions, fire and smoke" => {
            "Перекрашивает выстрелы, взрывы, огонь и дым"
        }
        "Bomb HUD" => "HUD бомбы",
        "Bomb timer and plant alert" => "Таймер бомбы и оповещение о закладке",
        "Spectator List" => "Список наблюдателей",
        "Players currently spectating you" => "Игроки, которые сейчас смотрят за вами",
        "Killfeed Saver" => "Сохранение киллфида",
        "Keep your kill notices visible across the round" => {
            "Сохраняет ваши уведомления об убийствах на весь раунд"
        }
        "FOV Circle" => "Круг FOV",
        "Aimbot FOV circle" => "Круг FOV аимбота",
        "Debug" => "Отладка",
        "On-screen debug info" => "Отладочная информация на экране",
        "Auto Bhop" => "Авто бхоп",
        "Hold Space to spam bunny hops" => "Удерживайте пробел для прыжков",
        "Auto Strafe" => "Авто стрейф",
        "Grenade Predict" => "Предсказание гранат",
        "Grenade trajectory, landing icon and fuse timer" => {
            "Траектория гранаты, иконка места падения и таймер взрыва"
        }
        "Aimbot" => "Аимбот",
        "Aim by writing view angles directly" => "Наведение прямой записью углов обзора",
        "Triggerbot" => "Триггербот",
        "Shoot the target under the crosshair" => "Стрельба по цели под прицелом",
        "RCS" => "RCS",
        "Recoil compensation by writing view angles" => "Компенсация отдачи через углы обзора",
        // Settings
        "Size" => "Размер",
        "Ignore Teammates" => "Игнорировать союзников",
        "Arrow Color" => "Цвет стрелки",
        "Custom Color" => "Свой цвет",
        "Only enemies" => "Только враги",
        "Visible model" => "Видимая модель",
        "Invisible (through walls)" => "Невидимая (сквозь стены)",
        "Color mode" => "Режим цвета",
        "Style" => "Стиль",
        "T color" => "Цвет T",
        "CT color" => "Цвет CT",
        "Custom color" => "Свой цвет",
        "Visible color" => "Цвет видимой",
        "Invisible color" => "Цвет невидимой",
        "Walls hue" => "Оттенок стен",
        "Walls saturation" => "Насыщенность стен",
        "Walls value" => "Яркость стен",
        "Overlay transparency" => "Прозрачность наложения",
        "Exposure" => "Экспозиция",
        "Skybox map" => "Карта скайбокса",
        "Skybox tint" => "Оттенок скайбокса",
        "Current map" => "Текущая карта",
        "Shots" => "Выстрелы",
        "Shots color" => "Цвет выстрелов",
        "Explosions" => "Взрывы",
        "Explosion color" => "Цвет взрывов",
        "Fire color" => "Цвет огня",
        "Smoke color" => "Цвет дыма",
        "Plant Alert" => "Оповещение о закладке",
        "Defuse Countdown" => "Отсчёт разминирования",
        "Keybind" => "Клавиша",
        "Activation" => "Активация",
        "Targeting" => "Наведение",
        "Friendlies" => "Союзники",
        "Flash Check" => "Проверка вспышки",
        "Wall Check" => "Проверка стен",
        "FOV" => "FOV",
        "Smooth" => "Плавность",
        "Inertia" => "Инерция",
        "Pitch Scale" => "Масштаб наклона",
        "Yaw Scale" => "Масштаб поворота",
        "Prediction" => "Предсказание",
        "Start Bullet" => "Пуля старта",
        "Head Only" => "Только в голову",
        "Head Mode" => "Режим головы",
        "Micro Adjust" => "Микро доводка",
        "Scope Check" => "Проверка прицела",
        "Velocity Check" => "Проверка скорости",
        "Delay Min" => "Мин. задержка",
        "Delay Max" => "Макс. задержка",
        "Shot Duration" => "Длительность выстрела",
        "After Shot" => "После выстрела",
        "After Shot Delay" => "Задержка после выстрела",
        "Pitch Strength" => "Сила наклона",
        "Yaw Strength" => "Сила поворота",
        "Acceleration" => "Ускорение",
        "Accel Pitch" => "Ускорение наклона",
        "Accel Yaw" => "Ускорение поворота",
        // Choices
        "Off" => "Выкл.",
        "On" => "Вкл.",
        "Smart" => "Умный",
        "Constant" => "Постоянная",
        "Hold" => "Удержание",
        "Toggle" => "Переключение",
        "Distance" => "Дистанция",
        "Player" => "Игрок",
        "Team" => "Команда",
        "Custom" => "Свой",
        "Visible / Invisible" => "Видимая / Невидимая",
        "Flat" => "Плоский",
        "Metallic" => "Металлик",
        "Glow" => "Свечение",
        "Texture" => "Текстура",
        "Night" => "Ночь",
        "Deep night" => "Глубокая ночь",
        "Dusk" => "Сумерки",
        "Dawn" => "Рассвет",
        "Default" => "По умолчанию",
        // Key binds
        "None" => "Нет",
        "Mouse 1" => "Мыш. 1",
        "Mouse 2" => "Мыш. 2",
        "Mouse 3" => "Мыш. 3",
        "Mouse 4" => "Мыш. 4",
        "Mouse 5" => "Мыш. 5",
        "Left Ctrl" => "Левый Ctrl",
        "Left Shift" => "Левый Shift",
        "Left Alt" => "Левый Alt",
        "Left Super" => "Левый Super",
        "Right Ctrl" => "Правый Ctrl",
        "Right Shift" => "Правый Shift",
        "Right Alt" => "Правый Alt",
        "Right Super" => "Правый Super",
        "Caps Lock" => "Caps Lock",
        "Print Screen" => "Print Screen",
        "Scroll Lock" => "Scroll Lock",
        "Page Up" => "Page Up",
        "Page Down" => "Page Down",
        "Press a key..." => "Нажмите клавишу...",
        // Settings window
        "Settings" => "Настройки",
        "Config" => "Конфиг",
        "New config name" => "Имя нового конфига",
        "Create" => "Создать",
        "in memory" => "в памяти",
        "Language" => "Язык",
        "English" => "Английский",
        "Russian" => "Русский",
        "Menu scale" => "Масштаб меню",
        "Version" => "Версия",
        "Disable cheat" => "Отключить чит",
        "This removes the menu, HUD and hooks." => {
            "Убирает меню, HUD и хуки. Игра продолжит работу."
        }
        "Click again to confirm" => "Нажмите ещё раз для подтверждения",
        "Cancel" => "Отмена",
        "Close" => "Закрыть",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The active language is process-global, so these tests must not overlap.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn english_is_the_identity() {
        let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
        set_language(UiLanguage::English);
        assert_eq!(tr("Settings"), "Settings");
        assert_eq!(tr_owned("Mouse 5"), "Mouse 5");
    }

    #[test]
    fn russian_translates_known_labels() {
        let _guard = SERIAL.lock().unwrap_or_else(|error| error.into_inner());
        set_language(UiLanguage::Russian);
        assert_eq!(tr("Settings"), "Настройки");
        assert_eq!(tr("Only enemies"), "Только враги");
        assert_eq!(tr_owned("Mouse 5"), "Мыш. 5");
        // Unknown labels fall through instead of disappearing.
        assert_eq!(tr_owned("some dynamic value"), "some dynamic value");
        set_language(UiLanguage::English);
    }
}
