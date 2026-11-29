<div align="center">

<p>
  <img src="logo.jpg" width="380" alt="Osiris CS2 logo">
</p>

# Osiris (Rust)

<img src="https://img.shields.io/badge/version-1.0.0-blue?style=for-the-badge" alt="Version 1.0.0">
<img src="https://img.shields.io/badge/CS2-Source%202-brightgreen?style=for-the-badge" alt="Counter-Strike 2">
<img src="https://img.shields.io/badge/build-Rust%20stable-orange?style=for-the-badge" alt="Build Rust stable">
<img src="https://img.shields.io/badge/loaders-LD__PRELOAD%20%7C%20DLL%20inject-9cf?style=for-the-badge" alt="LD_PRELOAD / DLL inject">
<img src="https://img.shields.io/badge/Linux-FCC624?style=for-the-badge&logo=linux&logoColor=black" alt="Linux">
<img src="https://img.shields.io/badge/Windows-0078D6?style=for-the-badge&logo=windows&logoColor=white" alt="Windows">
<img src="https://img.shields.io/badge/license-MIT-blue?style=for-the-badge" alt="License MIT">
<img src="https://img.shields.io/badge/vibecode-100%25-ff69b4?style=for-the-badge" alt="100% vibecode">
<img src="https://img.shields.io/badge/selfcode-0%25-lightgrey?style=for-the-badge" alt="0% selfcode">

**Injection base for Counter-Strike 2** — Rust-переписывание Osiris без C++,
Panorama-UI и внешних зависимостей: сигнатурный сканер, VMT-хук, чтение мира, конфиг,
диагностика сигнатур и слой фич с нейтральными командами отрисовки.

<br>

> [!WARNING]
> Osiris пишет в память процесса игры и работает в игровом потоке. Серверные
> античиты могут детектить и забанить — используйте только на своих / тестовых
> серверах и только там, где вы принимаете последствия.

<br>

## Developers

Developed by such legends as:

*   **OpenCode**:
    *   **Big Pickle** — архитектура Rust-порта, runtime, VMT-хук, сигнатуры
    *   **DeepSeek V4 Flash** — фичи, конфиг, overlay-слой, тесты
    *   **Mimo Code v2.6-flash** — инъекция, диагностика, документация
*   **Chat AI**:
    *   **DeepSeek** — дизайн, разделение задач, идеи
    *   **Gemini** — логотип, ревью README

**0% selfcode, 100% vibecode.**

## Quick Start

**1. Build**

```bash
cargo build --release
```

Produces:

```
target/release/libosiris.so       # Linux
target/release/osiris.dll         # Windows
target/release/osiris-diag        # CLI-отчёт по сигнатурам
```

**2. Start CS2 and wait until the client module is fully loaded**

**3. Inject**

Linux (`inject.sh` использует `gdb` и `dlopen` в уже запущенный процесс):

```bash
./inject.sh
```

Или через Steam launch options:

```
LD_PRELOAD=/absolute/path/to/target/release/libosiris.so %command%
```

Windows — любой DLL-инжектор для `osiris.dll`.

**4. Edit the config — no menu needed**

В игре меню нет: настройки лежат в текстовом файле и подхватываются
горячо. Правки сигнатур требуют перезапуска игры.

> [!NOTE]
> Никаких модов, загрузчиков и изменений файлов игры — библиотека живёт
> только в памяти процесса. Чистого unload нет: выйдите из игры.

<br>

## Build from Source

Prerequisites:

* **Rust stable** (edition 2021)
* **no external crates** — весь код на `std`
* для Windows-кросс-проверки с Linux: `rustup target add x86_64-pc-windows-gnu`

```bash
cargo test                 # 35 unit-тестов, игра не нужна
cargo build --release
cargo check --target x86_64-pc-windows-gnu
```

<br>

## Injection & Diagnostics

`inject.sh` — тонкая обёртка вокруг `gdb`:

| Command | Description |
|---------|-------------|
| `./inject.sh` | Найти `cs2` через `pidof` и `dlopen` библиотеку |
| `LD_PRELOAD=... %command%` | Загрузить библиотеку при запуске игры (Linux) |
| DLL injector | Загрузить `osiris.dll` в запущенный процесс (Windows) |
| `./target/release/osiris-diag --pid <pid>` | Отчёт по 23 сигнатурам чужого процесса |
| `./target/release/osiris-diag --pid <pid> --json` | То же, но JSON для скриптов |
| `OSIRIS_DIAG=1 ./target/release/osiris-diag --self --module libc.so.6` | Smoke-test механизма чтения |

Коды выхода `osiris-diag`: `0` — все сигнатуры найдены, `2` — есть
отсутствующие, `1` — ошибка аргументов/чтения. На Linux чтение чужого
процесса требует того же пользователя и разрешений ptrace
(`kernel.yama.ptrace_scope`); на Windows может потребоваться администратор.

<br>

## Features

### Runtime

* Точка входа без возни с загрузчиком: `.init_array` на Linux, `DllMain` на Windows
* Ждёт `libclient.so` / `client.dll` до 120 секунд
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

### ESP

* **Box data**: 8-угольная проекция пока не портирована — сейчас простая модель
  по origin с приблизительной высотой игрока
* Фильтр эвристический: жив, команда T/CT, здоровье `1..100`
* Размер экрана берётся из конфига (`esp.screen_width`, `esp.screen_height`)
* `Frame.player_boxes` содержит позицию, размер, здоровье, команду и флаг local
* Реальная отрисовка требует ImGui-бэкенда — сейчас данных нет на экране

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
* **Не применяется в игре**: нужны scene object updater и вызовы
  `SetSceneObjectAttributeFloat4` / `ManageGlowSceneObject` из игрового потока

### Signature Diagnostics

* `PatternSpec` поддерживает `read`, `abs` (RIP-relative) и `get`
* `Offsets::resolve` проверяет диапазон полей и пакетно сообщает промахи
* `osiris-diag` читает память по `/proc/<pid>/maps` + `/proc/<pid>/mem` (Linux)
  или `OpenProcess` + `ReadProcessMemory` (Windows)
* Каждый паттерн: имя, число совпадений, адрес/смещение, статус `ok` /
  `not found` / `ambiguous`
* `view_render`, `player_controller_handle`, `player_color_index` — опциональные:
  их отсутствие не мешает запуску

### Config

* Один плоский файл `~/OsirisCS2/configs/default.cfg` (Linux) или
  `%APPDATA%\OsirisCS2\configs\default.cfg` (Windows)
* `#` / `;` комментарии, булевы `1/true/yes/on`
* Оттенки `0..=359`, невалидные значения сохраняют предыдущее
* Неизвестные ключи игнорируются и пишутся в лог
* Журнал: `~/OsirisCS2/osiris.log` / `%APPDATA%\OsirisCS2\osiris.log`,
  уровень задаётся `OSIRIS_LOG=error|warn|info|debug|trace`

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
* Кроссплатформенный слой: `libclient.so` / `client.dll`, `mprotect` /
  `VirtualProtect`, `/proc` / Win32 APIs
* Сканер сигнатур с wildcard-байтами и тремя операциями разрешения
* VMT hook с копией таблицы; установка из отдельного потока, атомарная на x86
* Тик в игровом потоке через `OnRenderStart` + polling fallback
* `Snapshot` отделён от фич: `Game` читает память, фичи только обновляют `Frame`
* `Renderer` / `DrawList` не знают о GPU — место под будущий Dear ImGui бэкенд
* `osiris-diag` переиспользует тот же сканер, что и рантайм
* CI: `.github/workflows/rust.yml` (Linux test + build, Windows MSVC check)
* Файлы игры не трогаются — всё происходит в памяти процесса

## Maybe soon

Текущий todo — довести наблюдаемую часть до реального вида:

* **Render**:
  * Dear ImGui бэкенд: Vulkan `vkQueuePresentKHR` (Linux), D3D11/Vulkan
    (Windows), ввод, дескрипторы и render pass
  * Применение glow через scene objects и игровые функции
* **New**:
  * Glow для оружия, бомбы, гранат, дефьюз-китов и заложников
  * DefusingAlert, PostRoundTimer, KillfeedPreserver, ConVars
  * Inline-хуки, SDL `PeepEvents`, Windows syscall/CRT layer
* **Refactor**:
  * Перенести установку VMT-хука в игровой поток
  * Реальная проекция ESP по 8 углам и размер viewport из бэкенда

### How it works

```
libosiris.so / osiris.dll
          │
          ├─ entry        .init_array / DllMain → runtime::start()
          ├─ runtime      wait for client module → resolve 23 signatures
          ├─ render_hook  CViewRender::OnRenderStart, vtable[4]
          │               ├─ game thread: on_game_frame() → Shared::tick()
          │               └─ fallback: 60 Hz polling thread
          ├─ game         entity list, players, C4, view matrix → Snapshot
          ├─ features     BombTimer / PlantAlert / Esp / Glow → Frame
          ├─ config       mtime reload, atomic save
          └─ overlay      Frame → DrawList (ImGui backend не подключён)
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
│   ├── entry.rs            # .init_array / DllMain (не в osiris-diag)
│   ├── runtime.rs          # startup, game-thread tick, polling fallback
│   ├── render_hook.rs      # VMT-хук CViewRender::OnRenderStart
│   ├── platform/           # Linux и Windows: модули, память, защита страниц
│   ├── pattern/            # парсер/сканер паттернов, PatternSpec, Diagnostics
│   ├── cs2/                # константы, Offsets, сигнатуры
│   ├── game/               # чтение мира, world-to-screen
│   ├── features/           # BombTimer, PlantAlert, Esp, ModelGlow, OutlineGlow
│   ├── config/             # Config, GlowSettings, ConfigStore
│   ├── overlay.rs          # Renderer, OverlayRenderer, DrawList
│   ├── logging.rs          # файловый лог с OSIRIS_LOG
│   ├── paths.rs            # ~/OsirisCS2 / %APPDATA%\OsirisCS2
│   └── bin/osiris-diag.rs  # CLI-отчёт по сигнатурам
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

`~/OsirisCS2` on Linux and `%APPDATA%\OsirisCS2` on Windows:
`configs/default.cfg`, `osiris.log`. Файл создаётся при первом запуске.
Если домашний каталог недоступен, конфиг остаётся только в памяти.

</details>

<br>

<details>
<summary>Injection fails / no effect in game</summary>

Check that CS2 is fully loaded, `libclient.so` / `client.dll` is present, and
the library architecture matches the game (x86_64). On Linux `inject.sh`
needs `sudo` and `gdb`; alternatively use `LD_PRELOAD` at launch. Log level
`OSIRIS_LOG=debug` shows the full signature table.

</details>

<br>

<details>
<summary>Signatures are missing after a game update</summary>

Run `osiris-diag --pid <pid>` and compare names with the startup warning. The
runtime retries every 5 s while loading, then gives up on required patterns;
update `src/cs2/patterns.rs` and restart the game.

</details>

<br>

<details>
<summary>Why is ESP not drawn / glow not visible?</summary>

There is no GPU backend yet. `OverlayRenderer` builds `DrawList` commands, and
glow features publish `GlowTarget`s, but neither is applied to the game. This
is the next big step after the ImGui/scene-object layer.

</details>

<br>

<details>
<summary>Does it modify my game installation?</summary>

No game files are written. Runtime reads/writes process memory only; configs
and logs live in `OsirisCS2`. There is no clean runtime unload — restart the
game.

</details>

<br>

<details>
<summary>Which game / Rust versions are needed?</summary>

Counter-Strike 2 (Source 2), x86_64. Build: Rust stable, edition 2021, no
external crates. Windows cross-check from Linux uses
`x86_64-pc-windows-gnu`.

</details>

<br>

## Contributing

Issues and pull requests are welcome — signature updates, new modules,
renderer backend and translations of this README.

### Parts of the code are taken from:

- **Osiris** (original C++ project) — signatures, offsets, glow logic, HSB colors
- **Big Pickle / OpenCode** — Rust architecture and runtime port

## License

[MIT](LICENSE). Upstream Osiris is MIT; keep the attribution.

<br>
