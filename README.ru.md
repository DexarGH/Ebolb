<div align="center">

<p>
  <img src="logo/logo_mini.webp" width="380" alt="ebolb logo">
</p>

# EBOLB

<img src="https://img.shields.io/badge/version-1.0.0-blue?style=for-the-badge" alt="Version 0.0.0">
<img src="https://img.shields.io/badge/CS2-Source%202-brightgreen?style=for-the-badge" alt="Counter-Strike 2">
<img src="https://img.shields.io/badge/build-Rust%20stable-orange?style=for-the-badge" alt="Build Rust">
<img src="https://img.shields.io/badge/loader-GDB-9cf?style=for-the-badge" alt="GDB">
<img src="https://img.shields.io/badge/Linux-FCC624?style=for-the-badge&logo=linux&logoColor=black" alt="Linux">
<img src="https://img.shields.io/badge/license-MIT-blue?style=for-the-badge" alt="License MIT">
<img src="https://img.shields.io/badge/vibecode-100%25-ff69b4?style=for-the-badge" alt="100% vibecode">
<img src="https://img.shields.io/badge/selfcode-0%25-lightgrey?style=for-the-badge" alt="0% selfcode">

<br>

> [!WARNING]
> ebolb пишет в память процесса игры и работает в игровом потоке. Серверные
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

ebolb построен поверх [**Osiris**](https://github.com/danielkrupinski/Osiris) — оригинального C++ CS2 internal (базовая архитектура, сигнатуры, оффсеты).

Много готовых решений были взяты из [**deadlocked**](https://github.com/avitran0/deadlocked) (ветка `rust`).

Отдельное спасибо [**LinusWare**](https://www.linusware.org/)

## Quick Start

**1. Сборка**

```bash
cargo build --release
```

Результат:

```
target/release/libebolb.so       # Linux
target/release/ebolb-diag        # CLI-отчёт по сигнатурам
```

**2. Запустить CS2 и дождаться полной загрузки клиентского модуля**

**3. Инжект**

```bash
./inject.sh
```

**4. Открыть меню на 'Insert'**

<br>

## Build from Source

Prerequisites:

* **Rust stable** (edition 2021)
* **Linux x86_64** — Windows не поддерживается

```bash
cargo test                 
cargo build --release
```

<br>

## Injection & Diagnostics

`inject.sh` — тонкая обёртка вокруг `gdb`:

| Command | Description |
|---------|-------------|
| `./inject.sh` | Найти `cs2` через `pidof` и `dlopen` библиотеку |
| `./target/release/ebolb-diag --pid <pid>` | Отчёт по всем клиентским сигнатурам чужого процесса |
| `./target/release/ebolb-diag --pid <pid> --all` | Скан всех модулей каталога (client, scenesystem, panorama, schemasystem, particles) |
| `./target/release/ebolb-diag --pid <pid> --all --json` | То же, но JSON для скриптов |
| `./target/release/ebolb-diag --list` | Полный каталог сигнатур и fallback-оффсетов без подключения к игре |
| `./target/release/ebolb-diag --pid <pid> --json` | То же, но JSON для скриптов |
| `EBOLB_DIAG=1 ./target/release/ebolb-diag --self --module libc.so.6` | Smoke-test механизма чтения |

Коды выхода `ebolb-diag`: `0` — все сигнатуры найдены, `2` — есть отсутствующие, `1` — ошибка аргументов/чтения. Чтение чужого процесса требует того же пользователя и разрешений ptrace (`kernel.yama.ptrace_scope`).

<br>

## Offsets Dumper

`dumper/` — отдельный крейт: ждёт `cs2`, прогоняет все сигнатуры из `cs2::catalog` по всем загруженным модулям и пишет `dumper/offsets.txt` (RVA-адреса и отчёт по сигнатурам каждого модуля).

```bash
cd dumper
cargo build --release
./target/release/ebolb-dumper            # ждать cs2 и сдампить
./target/release/ebolb-dumper --pid 123 # или конкретный процесс
./target/release/ebolb-dumper --timeout 300 --output /tmp/offsets.txt
```

`build.rs` вшивает `dumper/offsets.txt` в бинарник; рантайм использует вшитую таблицу и откатывается на скан при отсутствии. После обновления игры перезапустите дампер.

<br>

## Features

* Combat
  * Aim Bot - я бот
  * Trigger Bot - стреляет, когда враг в прицеле
  * RCS - компенсирует отдачу
* HUD
  * Bomb HUD - показывает информацию о бомбе
  * FOV Circle - показывает круг, в котором работает аимбот
  * Game Info - показывает информацию об игре
  * Spectator List - уууу призраки
  * Killfeed Saver - сохраняет ваш киллфед до следующего раунда
  * Debug - вам это не нужно.
* World
  * Night Mode - вроде красиво, говорят
* ESP
  * Player ESP - рисует стрелку на экране
  * Chams - светяшки
* Misc
  * Auto Bhop + Auto Strafe - попрыгунчик и стрейф в воздухе
  * Grenade Predict - траектория, иконка приземления и таймер; сохраняет PiP-превью на тренировке

<br>

## Maybe soon
* **HUD**:
    * (функции из osiris)

### How it works

```
libebolb.so / ebolb.dll
          │
          ├─ entry             .init_array → runtime::start()
          ├─ runtime           wait for client module → resolve 23 signatures
          ├─ core::render_hook CViewRender::OnRenderStart, vtable[4]
          │                    ├─ game thread: on_game_frame() → Shared::tick()
          │                    └─ fallback: 60 Hz polling thread
          ├─ game              entity list, players, C4, view matrix → Snapshot
          ├─ game::control     view angles + single CreateMove hook
          ├─ features          combat / esp / hud / world / misc → Frame
          ├─ config            mtime reload, atomic save
          ├─ ui::panorama      Frame → HUD panels
          └─ ui::egui / input  menu, ESP, SDL/X11 input
```

<br>

## Project Layout

```
ebolb
├── src/
│   ├── lib.rs              # корень крейта, список модулей
│   ├── entry.rs            # .init_array (кроме ebolb-diag)
│   ├── runtime.rs          # запуск, тик игрового потока, fallback-опрос
│   ├── core/               # build/logging/paths/hooks/platform/pattern/render hook
│   ├── cs2/                # константы, Offsets, сигнатуры, ABI
│   ├── game/               # чтение мира, W2S, dump, освещение
│   │   └── control/        # углы обзора + единственный CreateMove hook
│   ├── features/           # combat/esp/hud/world/misc по вкладкам меню
│   ├── ui/                 # egui меню/ESP, Panorama HUD, ввод
│   ├── world/              # geometry, BVH, карта, VPK
│   ├── config/             # Config, настройки, ConfigStore
│   └── bin/ebolb-diag.rs   # CLI-отчёт по сигнатурам
├── dumper/                 # отдельный крейт: ждёт cs2 и пишет offsets.txt
├── build.rs                # читает dumper/offsets.txt и вшивает оффсеты
├── .ai.readme              # полная карта архитектуры для агентов
├── Cargo.toml
├── inject.sh               # gdb + dlopen в запущенный cs2
├── logo/                   # logo.png, logo_mini.webp
└── .github/workflows/rust.yml
```

<br>

## FAQ

<details>
<summary>Where are my configs and logs?</summary>

`~/ebolb`: `configs/*.cfg` (в меню настроек можно переключать и создавать конфиги), `ebolb.log`. Файл создаётся при первом запуске. Если домашний каталог недоступен, конфиг остаётся только в памяти.

</details>

<br>

<details>
<summary>Injection fails / no effect in game</summary>

Проверьте, что CS2 полностью загружен, `libclient.so` присутствует, архитектура совпадает (x86_64). `inject.sh` требует `sudo`+`gdb`.

</details>

<br>

<details>
<summary>Signatures are missing after a game update</summary>

Запустите `ebolb-diag --pid <pid>` и сравните с предупреждением при старте; обновите `src/cs2/patterns.rs` и перезапустите.

</details>

<br>

<details>
<summary>Why is ESP not drawn / glow not visible?</summary>

ESP и меню рисуются egui-оверлеем через Vulkan; HUD — панелями Panorama. Если ESP нет — проверьте строки `egui:` в `ebolb.log`. Chams патчит `DrawArray` в `libscenesystem.so` и создаёт нативные материалы через `libmaterialsystem2.so`; при успешном старте в логе есть `chams: DrawArray hooked at ...` и `chams: patched DrawArray vtable entry ...`. Если видно `LoadKV3 failed` или `CreateMaterial failed`, материал стиля не создался. `texture` оставляет оригинальный видимый материал; проход `Invisible (through walls)` по-прежнему использует материал через стены.

</details>

<br>

<details>
<summary>Does it modify my game installation?</summary>

Файлы игры не записываются. Рантайм читает/пишет только память процесса; конфиги и логи живут в `ebolb`. Чистого runtime-unload нет — перезапустите игру.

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

- **Osiris** (оригинальный C++ проект) — базовая архитектура, сигнатуры, оффсеты, логика glow, RGB-цвета
- **deadlocked** (ветка `rust`) — live `VPhysWorld` BVH, пайплайн карт/BVH, проверка видимости по костям

## License

[MIT](LICENSE). Upstream Osiris распространяется под MIT; сохраняйте атрибуцию.

<br>
