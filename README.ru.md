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

English version: [README.md](README.md)

## Developers

Developed by such legends as:

* **OpenCode**:
  * **Big Pickle** — Основной кодер
* **FreeBuff**
  * **DeepSeek v4.1 flash** — Перепись на rust + доп кодер
  * **Beam 1.0** — порт UI-меню

**0% selfcode, 100% vibecode.**

## Project origins

VibeKill построен поверх [**Osiris**](https://github.com/danielkrupinski/Osiris) — оригинального C++ CS2 internal (базовая архитектура, сигнатуры, оффсеты).

Много готовых решений были взяты из [**deadlocked**](https://github.com/avitran0/deadlocked) (ветка `rust`).

Отдельное спасибо [**LinusWare**](https://www.linusware.org/)

## Quick Start

**1. Сборка**

```bash
cargo build --release
```

Результат:

```
target/release/libvibekill.so       # Linux
target/release/vibekill-diag        # CLI-отчёт по сигнатурам
```

**2. Запустить CS2 и дождаться полной загрузки клиентского модуля**

**3. Инжект**

Linux (`inject.sh` использует `gdb` и `dlopen` в уже запущенный процесс):

```bash
./inject.sh
```

Или через Steam launch options:

```
LD_PRELOAD=/absolute/path/to/target/release/libvibekill.so %command%
```
**4. Открыть меню на 'Insert'**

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

Коды выхода `vibekill-diag`: `0` — все сигнатуры найдены, `2` — есть отсутствующие, `1` — ошибка аргументов/чтения. Чтение чужого процесса требует того же пользователя и разрешений ptrace (`kernel.yama.ptrace_scope`).

<br>

## Offsets Dumper

`dumper/` — отдельный крейт: ждёт `cs2`, прогоняет все сигнатуры и пишет `dumper/offsets.txt` (RVA-адреса).

```bash
cd dumper
cargo build --release
./target/release/vibekill-dumper            # ждать cs2 и сдампить
./target/release/vibekill-dumper --pid 123 # или конкретный процесс
./target/release/vibekill-dumper --timeout 300 --output /tmp/offsets.txt
```

`build.rs` вшивает `dumper/offsets.txt` в бинарник; рантайм использует вшитую таблицу и откатывается на скан при отсутствии. После обновления игры перезапустите дампер.

<br>

## Features

### Runtime

* Точка входа без возни с загрузчиком: `.init_array`
* Ждёт `libclient.so` до 120 секунд
* Разрешает 23 сигнатуры, все промахи сообщает одним списком и повторяет каждые 5 с
* VMT-хук `CViewRender::OnRenderStart` (индекс 4) — фичи тикают в игровом потоке 60 раз в секунду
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
* Работает только в окне `0..10` секунд до `arming_end`, чтобы не реагировать на чужое оружие
* Переключатель: `bomb_plant_alert.enabled`

### ESP (Player Info In World)

* Рисуется как `PlayerInfoInWorld` (Osiris): стрелка команды + число HP с тенью. Рамок/полос нет.
* Фильтр эвристический: жив, команда T/CT, здоровье `1..100`; локальный игрок не рисуется
* **Box data**: 8-угольная проекция пока не портирована — сейчас простая модель по origin с приблизительной высотой игрока
* Размер экрана берётся из реального X11-дисплея (fallback — конфиг)
* `Frame.player_boxes` содержит позицию, размер, здоровье, команду и флаг local
* Команды отрисовки публикуются в `overlay::DrawList` и растеризуются полноэкранным X11-окном с прозрачным фоном (`overlay_window.rs`)

### Model Glow / Outline Glow

* Два независимых прохода с общим набором ключей `glow.model.*` / `glow.outline.*`
* Режимы цвета: `player_or_team`, `team`, `health`, `enemy_ally`
* `player_or_team` читает индекс цвета игрока из контроллера (`0..4`) и падает к цвету команды, если сигнатура не найдена или индекс некорректен
* HSB → RGB портирован 1:1 из upstream `Utils/ColorUtils.h` (6 сегментов)
* Model: насыщенность `1.0`, альфа `255`, fallback белый
* Outline: насыщенность `0.5`, альфа `102`, fallback `(191,191,191,102)`
* Фильтры: не local, здоровье > 0, команда 2/3, `only_enemies` считает неизвестное отношение врагом (`value_or(true)`)
* Пока только игроки: оружие, бомба, гранаты, дефьюз-киты и заложники не классифицируются
* **Outline** записывается в `CGlowProperty` каждого игрока каждый тик (контур, как `OutlineGlow` у Osiris).
* **Model** glow подсвечивает всю модель через атрибуты scene-объекта (`SpawnInvulnerability`, `InvulnerabilityColor`); цепочка атрибутов разрешается один раз в рантайме.

### Signature Diagnostics

* `PatternSpec` поддерживает `read`, `abs` (RIP-relative) и `get`
* `Offsets::resolve` проверяет диапазон полей и пакетно сообщает промахи
* `vibekill-diag` читает память по `/proc/<pid>/maps` + `/proc/<pid>/mem`
* Каждый паттерн: имя, число совпадений, адрес/смещение, статус `ok` / `not found` / `ambiguous`
* `view_render`, `player_controller_handle`, `player_color_index` — опциональные: их отсутствие не мешает запуску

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

* **Combat**:
    * Trigget Bot
    * RCS
* **HUD**:
    * (функционал из osiris)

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

`~/VibeKill`: `configs/default.cfg`, `vibekill.log`. Файл создаётся при первом запуске. Если домашний каталог недоступен, конфиг остаётся только в памяти.

</details>

<br>

<details>
<summary>Injection fails / no effect in game</summary>

Проверьте, что CS2 полностью загружен, `libclient.so` присутствует, архитектура совпадает (x86_64). `inject.sh` требует `sudo`+`gdb`; или `LD_PRELOAD`. `VIBEKILL_LOG=debug` показывает таблицу сигнатур.

</details>

<br>

<details>
<summary>Signatures are missing after a game update</summary>

Запустите `vibekill-diag --pid <pid>` и сравните с предупреждением при старте; обновите `src/cs2/patterns.rs` и перезапустите.

</details>

<br>

<details>
<summary>Why is ESP not drawn / glow not visible?</summary>

ESP растеризуется полноэкранным X11-оверлеем; если нет — проверьте `vibekill.log`. Outline glow пишет в `CGlowProperty` каждый тик; если не виден — смещение `m_Glow` устарело (перезапустите `vibekill-dumper`). Model glow повторяет попытки, пока цепочка scene-объекта не разрешится.

</details>

<br>

<details>
<summary>Does it modify my game installation?</summary>

Файлы игры не записываются. Рантайм читает/пишет только память процесса; конфиги и логи живут в `VibeKill`. Чистого runtime-unload нет — перезапустите игру.

</details>

<br>

<details>
<summary>Which game / Rust versions are needed?</summary>

Counter-Strike 2 (Source 2), Linux x86_64. Сборка: Rust stable, edition 2021, без внешних крейтов.

</details>

<br>

## Contributing

Issues и pull requests приветствуются — обновления сигнатур, новые модули, бэкенд рендерера и переводы этого README.

### Parts of the code are taken from:

- **Osiris** (оригинальный C++ проект) — базовая архитектура, сигнатуры, оффсеты, логика glow, цвета HSB
- **deadlocked** (ветка `rust`) — live `VPhysWorld` BVH, пайплайн карт/BVH, проверка видимости по костям

## License

[MIT](LICENSE). Upstream Osiris распространяется под MIT; сохраняйте атрибуцию.

<br>
