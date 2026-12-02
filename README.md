<div align="center">

<p>
  <img src="logo.jpg" width="380" alt="VibeKill logo">
</p>

# VibeKill

<img src="https://img.shields.io/badge/version-1.0.0-blue?style=for-the-badge" alt="Version 0.0.0">
<img src="https://img.shields.io/badge/CS2-Source%202-brightgreen?style=for-the-badge" alt="Counter-Strike 2">
<img src="https://img.shields.io/badge/build-Rust%20stable-orange?style=for-the-badge" alt="Build Rust">
<img src="https://img.shields.io/badge/loader-LD__PRELOAD-9cf?style=for-the-badge" alt="LD Preload">
<img src="https://img.shields.io/badge/Linux-FCC624?style=for-the-badge&logo=linux&logoColor=black" alt="Linux">
<img src="https://img.shields.io/badge/license-MIT-blue?style=for-the-badge" alt="License MIT">
<img src="https://img.shields.io/badge/vibecode-100%25-ff69b4?style=for-the-badge" alt="100% vibecode">
<img src="https://img.shields.io/badge/selfcode-0%25-lightgrey?style=for-the-badge" alt="0% selfcode">

<br>

> [!WARNING]
> VibeKill пишет в память процесса игры и работает в игровом потоке. Серверные
> античиты могут детектить и забанить — используйте только на своих / тестовых
> серверах и только там, где вы принимаете последствия.

<div align="left">
<br>

## Developers

Developed by such legends as:

*   **OpenCode**:
    *   **Big Pickle** — Основной кодер
*   **FreeBuff**
    *   **DeepSeek v4.1 flash** - Перепись на rust + доп кодер
    *   **Beam 1.0** - порт UI-меню

**0% selfcode, 100% vibecode.**

## Project origins

VibeKill is built on top of [**Osiris**](https://github.com/danielkrupinski/Osiris),
the original C++ CS2 internal. Osiris is the base project: its architecture,
signatures, offsets and most gameplay features were the starting point.

The project started as a beta rewrite and is now an independent project.

Ideas and ready-made solutions for the live physics BVH, map parsing and
per-bone visibility checks were taken from
[**deadlocked**](https://github.com/avitran0/deadlocked) (the `rust` branch).

## Quick Start

**1. Build**

```bash
cargo build --release
```

Produces:

```
target/release/libvibekill.so       # Linux
target/release/vibekill-diag        # CLI-отчёт по сигнатурам
```

**2. Start CS2 and wait until the client module is fully loaded**

**3. Inject**

Linux (`inject.sh` использует `gdb` и `dlopen` в уже запущенный процесс):

```bash
./inject.sh
```

Или через Steam launch options:

```
LD_PRELOAD=/absolute/path/to/target/release/libvibekill.so %command%
```


**4. Open the menu with `INSERT`**

Меню открывается отдельным X11-окном поверх игры. Встроенный в
`libscenesystem.so` Dear ImGui в этой сборке CS2 не рендерится (игра ни разу
не вызывает `ImGui::Render` — это тулзовый путь движка), поэтому меню рисует
само себя: свой поток, свой `X11`-оверлей, программный растеризатор. Вкладки
`Bomb`, `ESP` и `Glow` показывают только те модули, которые реально есть в
конфиге: переключатель карточки пишет тот же ключ, что читает рантайм,
ползунки меняют реальные hue, а `ПКМ` по карточке открывает панель настроек.
Панель настроек — отдельное окно: её можно перетащить за заголовок в любое
место экрана. Изменения сразу сохраняются в `~/VibeKill/configs/default.cfg`
и подхватываются hot-reload'ом. Закрыть меню — `INSERT` или крестик. Если
фокус уходит из игры, меню (вместе с панелями) скрывается и само появляется
снова, когда игра возвращает фокус.

Пока меню открыто, оно полностью забирает ввод: окно размером с экран и
область ввода — всё окно целиком, поэтому куда бы ни ушёл курсор, он остаётся
над окном меню, CS2 не получает `EnterNotify` и не может перехватить
управление. Само окно полупрозрачное: через фон просвечивает игра, а
прямоугольник меню остаётся непрозрачным. Фон рисуется один раз при открытии,
а при перетаскивании меню перерисовывается только освобождённый участок —
«следов» предыдущих кадров не остаётся. Каждый тик меню ещё и перезахватывает
клавиатурный фокус и перезабирает свои grab'ы, если игра их отняла, а также
поднимает окно над CS2 (иначе игра может быть активирована поверх меню);
`XGrabPointer` с confine для этого не годится — CS2 сам держит указатель для
mouse-look, и такой захват отклоняется.

Чтобы запустить сеть без меню (CI, headless), установите `VIBEKILL_NO_UI=1`.

> [!NOTE]
> `INSERT` читается из физического состояния клавиатуры SDL внутри процесса
> игры (плюс пассивный X11-grab), поэтому работает и когда фокус у игры.
> Правки сигнатур требуют перезапуска игры.

> [!NOTE]
> Никаких модов, загрузчиков и изменений файлов игры — библиотека живёт
> только в памяти процесса. Чистого unload нет: выйдите из игры.

<br>

## Build from Source

Prerequisites:

* **Rust stable** (edition 2021)
* **Linux x86_64** — Windows не поддерживается
* **no external crates** — весь код на `std`

```bash
cargo test                 # 35 unit-тестов, игра не нужна
cargo build --release
```

<br>

## Injection & Diagnostics

`inject.sh` — тонкая обёртка вокруг `gdb`:

| Command | Description |
|---------|-------------|
| `./inject.sh` | Найти `cs2` через `pidof` и `dlopen` библиотеку |
| `LD_PRELOAD=... %command%` | Загрузить библиотеку при запуске игры (Linux) |
| `./target/release/vibekill-diag --pid <pid>` | Отчёт по 23 сигнатурам чужого процесса |
| `./target/release/vibekill-diag --pid <pid> --json` | То же, но JSON для скриптов |
| `VIBEKILL_DIAG=1 ./target/release/vibekill-diag --self --module libc.so.6` | Smoke-test механизма чтения |

Коды выхода `vibekill-diag`: `0` — все сигнатуры найдены, `2` — есть
отсутствующие, `1` — ошибка аргументов/чтения. Чтение чужого процесса
требует того же пользователя и разрешений ptrace
(`kernel.yama.ptrace_scope`).

<br>

## Offsets Dumper

`dumper/` — отдельный крейт. Он ждёт запуска `cs2`, цепляется к процессу
read-only, прогоняет все сигнатуры из `cs2::SPECS` по `libclient.so` и
пишет `dumper/offsets.txt`. Адреса сохраняются как RVA от базы модуля,
поэтому переживают перезапуск игры; в файл также попадают отчёт по
сигнатурам и сами паттерны.

Если игра уже загрузила `libscenesystem.so`, дампер дополнительно прогоняет
`cs2::imgui::SPECS` по этому модулю и пишет шесть адресов ImGui
(`GImGui`, `ImGui::Render`, `GetForegroundDrawList`, `AddRect`, `AddText`,
`IsKeyPressed`) с типом `imgui_address`. Они вшиваются в бинарник
(`IMGUI_DUMPED`) и используются внутриигровым меню вместо констант;
если секции нет, меню падает обратно на константы в `ingame_ui.rs`.

```bash
cd dumper
cargo build --release
./target/release/vibekill-dumper            # ждать cs2 и сдампить
./target/release/vibekill-dumper --pid 123 # или конкретный процесс
./target/release/vibekill-dumper --timeout 300 --output /tmp/offsets.txt
```

`build.rs` основного крейта читает `dumper/offsets.txt` (путь можно
переопределить через `VIBEKILL_OFFSETS`) и вшивает значения в бинарник.
В рантайме `Offsets` берёт вшитую таблицу и не сканирует сигнатуры; если
файла нет или он неполный — падает обратно на скан. После обновления игры
перезапустите дампер и пересоберите проект.

<br>

## Features

### Runtime

* Точка входа без возни с загрузчиком: `.init_array`
* Ждёт `libclient.so` до 120 секунд
* Разрешает 23 сигнатуры, все промахи сообщает одним списком и повторяет каждые 5 с
* VMT-хук `CViewRender::OnRenderStart` (индекс 4) — фичи тикают в игровом
  потоке 60 раз в секунду
* Если `view_render` не найден или хук не встал — остаётся polling-поток
* `CViewRender` меняется на новой карте / при реконнекте — ставится новый хук
* Конфиг перечитывается по mtime, сохранение атомарное (`default.new` → rename)

### Bomb Timer

* Оставшееся время до взрыва и имя сайта (индекс)
* Признак начавшегося дефуза и обратный отсчёт до его конца
* Цвет/статус дефуза: можно ли ещё дефузить до взрыва
* Переключатели: `bomb_timer.enabled`, `bomb_timer.show_defuse_countdown`

### Bomb Plant Alert

* Показывает время до конца постановки бомбы из активной C4
* Работает только в окне `0..10` секунд до `arming_end`, чтобы не реагировать
  на чужое оружие
* Переключатель: `bomb_plant_alert.enabled`

### ESP (Player Info In World)

* Рисуется как `PlayerInfoInWorld` в оригинальном Osiris: под моделью игрока
  стрелка в цвете команды с чёрной тенью, под ней число HP (красный → зелёный)
  с такой же тенью. Рамок и полос здоровья нет — upstream тоже их не рисует
* Фильтр эвристический: жив, команда T/CT, здоровье `1..100`; локальный игрок
  не рисуется
* **Box data**: 8-угольная проекция пока не портирована — сейчас простая модель
  по origin с приблизительной высотой игрока
* Размер экрана берётся из реального X11-дисплея (fallback — конфиг)
* `Frame.player_boxes` содержит позицию, размер, здоровье, команду и флаг local
* Команды отрисовки публикуются в `overlay::DrawList` и растеризуются
  полноэкранным X11-окном с прозрачным фоном (`overlay_window.rs`)

### Model Glow / Outline Glow

* Два независимых прохода с общим набором ключей `glow.model.*` / `glow.outline.*`
* Режимы цвета: `player_or_team`, `team`, `health`, `enemy_ally`
* `player_or_team` читает индекс цвета игрока из контроллера (`0..4`) и падает
  к цвету команды, если сигнатура не найдена или индекс некорректен
* HSB → RGB портирован 1:1 из upstream `Utils/ColorUtils.h` (6 сегментов)
* Model: насыщенность `1.0`, альфа `255`, fallback белый
* Outline: насыщенность `0.5`, альфа `102`, fallback `(191,191,191,102)`
* Фильтры: не local, здоровье > 0, команда 2/3, `only_enemies` считает
  неизвестное отношение врагом (`value_or(true)`)
* Пока только игроки: оружие, бомба, гранаты, дефьюз-киты и заложники не
  классифицируются
* **Outline** применяется через `CGlowProperty` модели игрока: каждый тик
  пишутся `m_iGlowType = 3`, `m_glowColorOverride` и `m_bGlowing` (смещения из
  дампа схемы клиента, см. `cs2::ENTITY_GLOW`); это именно контур, как
  `OutlineGlow` у Osiris
* **Model** glow, как у Osiris, идёт через scene object'ы: на них пишутся те же
  атрибуты, что игра ставит на время спавн-защиты — `SpawnInvulnerability` и
  `InvulnerabilityColor` (murmur2-хеши в `cs2::GLOW_SPAWN_INVULNERABILITY`).
  Модель подсвечивается целиком, а не контуром. Смещения цепочки
  `CRenderComponent → updaters → CSceneObject → attributes` не входят в дамп и
  определяются один раз структурной проверкой (`Game::scene_layout`); если
  цепочка не сошлась, model glow отключается с warn в лог

### Signature Diagnostics

* `PatternSpec` поддерживает `read`, `abs` (RIP-relative) и `get`
* `Offsets::resolve` проверяет диапазон полей и пакетно сообщает промахи
* `vibekill-diag` читает память по `/proc/<pid>/maps` + `/proc/<pid>/mem`
* Каждый паттерн: имя, число совпадений, адрес/смещение, статус `ok` /
  `not found` / `ambiguous`
* `view_render`, `player_controller_handle`, `player_color_index` — опциональные:
  их отсутствие не мешает запуску

### Config

* Один плоский файл `~/VibeKill/configs/default.cfg`
* `#` / `;` комментарии, булевы `1/true/yes/on`
* Оттенки `0..=359`, невалидные значения сохраняют предыдущее
* Неизвестные ключи игнорируются и пишутся в лог
* Журнал: `~/VibeKill/vibekill.log`, уровень задаётся
  `VIBEKILL_LOG=error|warn|info|debug|trace`

```ini
bomb_timer.enabled = true
bomb_timer.show_defuse_countdown = true
bomb_plant_alert.enabled = true
esp.enabled = true
esp.screen_width = 1920
esp.screen_height = 1080

glow.model.enabled = true
glow.model.players = true
glow.model.only_enemies = true
glow.model.player_color_mode = player_or_team
glow.model.player_blue_hue = 215
glow.model.team_t_hue = 35
glow.model.team_ct_hue = 220

glow.outline.enabled = false
glow.outline.player_color_mode = team
```

Секции `glow.model.*` и `glow.outline.*` независимы и принимают одинаковый
набор ключей.

<br>

## Technical features

* Rust, `edition 2021`, **zero dependencies**, `panic = "abort"` в release
* Linux-слой: `libclient.so`, `mprotect`, `/proc/<pid>/maps` + `/proc/<pid>/mem`
* Сканер сигнатур с wildcard-байтами и тремя операциями разрешения
* VMT hook с копией таблицы; установка из отдельного потока, атомарная на x86
* Тик в игровом потоке через `OnRenderStart` + polling fallback
* `Snapshot` отделён от фич: `Game` читает память, фичи только обновляют `Frame`
* Меню — собственное X11-окно из процесса игры, программный растеризатор
* `INSERT` — SDL `GetKeyboardState` + пассивный X11-grab (работает с фокусом игры)
* `Renderer` / `DrawList` не знают о GPU и пока не имеют in-game бэкенда
* `vibekill-diag` переиспользует тот же сканер, что и рантайм
* CI: `.github/workflows/rust.yml` (Linux test + build)
* Файлы игры не трогаются — всё происходит в памяти процесса

## Maybe soon

Текущий todo — довести наблюдаемую часть до реального вида:

* **Render**:
  * Glow для большего числа сущностей (сейчас только игроки)
  * Масштабирование меню/ESP под нестандартный DPI
* **New**:
  * Glow для оружия, бомбы, гранат, дефьюз-китов и заложников
  * DefusingAlert, PostRoundTimer, KillfeedPreserver, ConVars
  * Inline-хуки, SDL `PeepEvents`
* **Refactor**:
  * Перенести установку VMT-хука в игровой поток
  * Реальная проекция ESP по 8 углам и размер viewport из бэкенда

### How it works

```
libvibekill.so / vibekill.dll
          │
          ├─ entry        .init_array → runtime::start()
          ├─ runtime      wait for client module → resolve 23 signatures
          ├─ render_hook  CViewRender::OnRenderStart, vtable[4]
          │               ├─ game thread: on_game_frame() → Shared::tick()
          │               └─ fallback: 60 Hz polling thread
          ├─ game         entity list, players, C4, view matrix → Snapshot
          ├─ features     BombTimer / PlantAlert / Esp / Glow → Frame
          ├─ config       mtime reload, atomic save
          ├─ overlay      Frame → DrawList
          └─ ingame_ui    X11 menu window thread + INSERT detection
```

Unload пока нет: процесс игры перезапускается, состояние живёт в static-ах.

<br>

## Hotkeys

| Key | Action |
|-----|--------|
| — | In-game меню и хоткеи удалены намеренно |
| config file | Правка настроек без перезапуска |
| game restart | При обновлении игры / смене сигнатур |

<br>

## Project Layout

```
VibeKill
├── src/
│   ├── lib.rs              # корень крейта, список модулей
│   ├── entry.rs            # .init_array (не в vibekill-diag)
│   ├── runtime.rs          # startup, game-thread tick, polling fallback
│   ├── render_hook.rs      # VMT-хук CViewRender::OnRenderStart
│   ├── platform/           # Linux: модули, память, защита страниц
│   ├── pattern/            # парсер/сканер паттернов, PatternSpec, Diagnostics
│   ├── cs2/                # константы, Offsets, сигнатуры
│   ├── game/               # чтение мира, world-to-screen
│   ├── features/           # BombTimer, PlantAlert, Esp, ModelGlow, OutlineGlow
│   ├── config/             # Config, GlowSettings, ConfigStore
│   ├── overlay.rs          # Renderer, OverlayRenderer, DrawList
│   ├── logging.rs          # файловый лог с VIBEKILL_LOG
│   ├── paths.rs            # ~/VibeKill
│   └── bin/vibekill-diag.rs  # CLI-отчёт по сигнатурам
├── dumper/                 # отдельный крейт: ждёт cs2 и пишет offsets.txt
├── build.rs                # читает dumper/offsets.txt и вшивает оффсеты
├── .ai.readme              # полная карта архитектуры для агентов
├── Cargo.toml
├── inject.sh               # gdb + dlopen в запущенный cs2
├── logo.jpg
└── .github/workflows/rust.yml
```

<br>

## FAQ

<details>
<summary>Where are my configs and logs?</summary>

`~/VibeKill`: `configs/default.cfg`, `vibekill.log`. Файл создаётся при первом
запуске.
Если домашний каталог недоступен, конфиг остаётся только в памяти.

</details>

<br>

<details>
<summary>Injection fails / no effect in game</summary>

Check that CS2 is fully loaded, `libclient.so` is present, and
the library architecture matches the game (x86_64). `inject.sh`
needs `sudo` and `gdb`; alternatively use `LD_PRELOAD` at launch. Log level
`VIBEKILL_LOG=debug` shows the full signature table.

</details>

<br>

<details>
<summary>Signatures are missing after a game update</summary>

Run `vibekill-diag --pid <pid>` and compare names with the startup warning. The
runtime retries every 5 s while loading, then gives up on required patterns;
update `src/cs2/patterns.rs` and restart the game.

</details>

<br>

<details>
<summary>Why is ESP not drawn / glow not visible?</summary>

ESP is rasterized by the full-screen X11 overlay (`overlay_window.rs`): if it
is missing, check `vibekill.log` for `esp overlay: no 32-bit ARGB visual or
libXext`. Outline glow is written into each player's `CGlowProperty` every tick;
if it does not show, the `m_Glow` offset in `src/cs2/mod.rs` no longer matches
the game build (rerun `vibekill-dumper`). Model glow uses the scene-object
attribute chain: when it cannot be validated (e.g. outside a match), the log
repeats once: `model glow: scene-object chain not resolved yet; retrying`.

</details>

<br>

<details>
<summary>Does it modify my game installation?</summary>

No game files are written. Runtime reads/writes process memory only; configs
and logs live in `VibeKill`. There is no clean runtime unload — restart the
game.

</details>

<br>

<details>
<summary>Which game / Rust versions are needed?</summary>

Counter-Strike 2 (Source 2), Linux x86_64. Build: Rust stable, edition 2021,
no external crates.

</details>

<br>

## Contributing

Issues and pull requests are welcome — signature updates, new modules,
renderer backend and translations of this README.

### Parts of the code are taken from:

- **Osiris** (original C++ project) — base architecture, signatures, offsets, glow logic, HSB colors
- **deadlocked** (`rust` branch) — live `VPhysWorld` BVH, map/BVH pipeline, per-bone visibility
- **Big Pickle / OpenCode** — Rust architecture and runtime port

## License

[MIT](LICENSE). Upstream Osiris is MIT; keep the attribution.

<br>
