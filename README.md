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
> VibeKill writes to the game process memory and runs in the game thread. Server-side anticheats may detect and ban it — use only on your own / test servers where you accept the consequences.

<div align="left">
<br>

Русская версия: [README.ru.md](README.ru.md)

## Developers

Developed by such legends as:

* **OpenCode**:
  * **Big Pickle** — Main coder
* **FreeBuff**
  * **DeepSeek v4.1 flash** — Rust rewrite + extra coding
  * **Beam 1.0** — UI menu port

**0% selfcode, 100% vibecode.**

## Project origins

VibeKill is built on top of [**Osiris**](https://github.com/danielkrupinski/Osiris), the original C++ CS2 internal (base architecture, signatures, offsets).

Many ready-made solutions were taken from [**deadlocked**](https://github.com/avitran0/deadlocked) (the `rust` branch).

Special thanks [**LinusWare**](https://www.linusware.org/)

## Quick Start

**1. Build**

```bash
cargo build --release
```

Produces:

```
target/release/libvibekill.so       # Linux
target/release/vibekill-diag        # CLI signature report
```

**2. Start CS2 and wait until the client module is fully loaded**

**3. Inject**

Linux (`inject.sh` uses `gdb` and `dlopen` into an already running process):

```bash
./inject.sh
```

Or via Steam launch options:

```
LD_PRELOAD=/absolute/path/to/target/release/libvibekill.so %command%
```

**4. Open menu on 'Insert'**

<br>

## Build from Source

Prerequisites:

* **Rust stable** (edition 2021)
* **Linux x86_64** — Windows is not supported
* **no external crates** — everything is `std`

```bash
cargo test                 # 35 unit tests, no game needed
cargo build --release
```

<br>

## Injection & Diagnostics

`inject.sh` — thin wrapper around `gdb`:

| Command | Description |
|---------|-------------|
| `./inject.sh` | Find `cs2` via `pidof` and `dlopen` the library |
| `LD_PRELOAD=... %command%` | Load the library at game launch (Linux) |
| `./target/release/vibekill-diag --pid <pid>` | Report on 23 signatures in another process |
| `./target/release/vibekill-diag --pid <pid> --json` | Same, JSON for scripts |
| `VIBEKILL_DIAG=1 ./target/release/vibekill-diag --self --module libc.so.6` | Smoke-test the read mechanism |

`vibekill-diag` exit codes: `0` — all signatures found, `2` — some missing, `1` — argument/read error. Reading another process requires the same user and ptrace permissions (`kernel.yama.ptrace_scope`).

<br>

## Offsets Dumper

`dumper/` is a separate crate that waits for `cs2`, runs all signatures and writes `dumper/offsets.txt` (RVA addresses).

```bash
cd dumper
cargo build --release
./target/release/vibekill-dumper            # wait for cs2 and dump
./target/release/vibekill-dumper --pid 123 # or a specific process
./target/release/vibekill-dumper --timeout 300 --output /tmp/offsets.txt
```

`build.rs` bakes `dumper/offsets.txt` into the binary; runtime uses the baked table and falls back to scanning if missing. Rerun the dumper after a game update.

<br>

## Features

### Runtime

* Entry point with no loader hassle: `.init_array`
* Waits up to 120s for `libclient.so`
* Resolves 23 signatures, reports all misses in one list, retries every 5s
* VMT hook `CViewRender::OnRenderStart` (index 4) — features tick in the game thread 60 times per second
* If `view_render` is not found or the hook fails — polling thread remains
* `CViewRender` changes on a new map / reconnect — a new hook is installed
* Config is re-read by mtime, saved atomically (`default.new` → rename)

### Bomb Timer

* Time remaining until explosion and site name (index)
* Defuse started flag and countdown to defuse end
* Defuse color/status: whether defuse is still possible before explosion
* Toggles: `bomb_timer.enabled`, `bomb_timer.show_defuse_countdown`

### Bomb Plant Alert

* Shows time until bomb planting finishes from the active C4
* Active only in the `0..10` second window before `arming_end`, to avoid reacting to other weapons
* Toggle: `bomb_plant_alert.enabled`

### ESP (Player Info In World)

* Drawn as `PlayerInfoInWorld` (Osiris): team-colored arrow + HP number with shadows. No boxes/bars.
* Heuristic filter: alive, T/CT team, HP `1..100`; local player is not drawn
* **Box data**: 8-corner projection is not ported yet — currently a simple origin model with approximate player height
* Screen size is taken from the real X11 display (fallback — config)
* `Frame.player_boxes` contains position, size, health, team and local flag
* Render commands are published to `overlay::DrawList` and rasterized by a full-screen X11 window with a transparent background (`overlay_window.rs`)

### Model Glow / Outline Glow

* Two independent passes sharing the key sets `glow.model.*` / `glow.outline.*`
* Color modes: `player_or_team`, `team`, `health`, `enemy_ally`
* `player_or_team` reads the player color index from the controller (`0..4`) and falls back to team color if the signature is missing or the index is invalid
* HSB → RGB ported 1:1 from upstream `Utils/ColorUtils.h` (6 segments)
* Model: saturation `1.0`, alpha `255`, fallback white
* Outline: saturation `0.5`, alpha `102`, fallback `(191,191,191,102)`
* Filters: not local, HP > 0, team 2/3, `only_enemies` treats unknown relation as enemy (`value_or(true)`)
* Players only for now: weapons, bomb, grenades, defuse kits and hostages are not classified
* **Outline** is written to each player's `CGlowProperty` every tick (contour, like Osiris `OutlineGlow`).
* **Model** glow highlights the whole model via scene-object attributes (`SpawnInvulnerability`, `InvulnerabilityColor`); the attribute chain is resolved once at runtime.

### Signature Diagnostics

* `PatternSpec` supports `read`, `abs` (RIP-relative) and `get`
* `Offsets::resolve` validates field ranges and reports misses in batch
* `vibekill-diag` reads memory via `/proc/<pid>/maps` + `/proc/<pid>/mem`
* Each pattern: name, match count, address/offset, status `ok` / `not found` / `ambiguous`
* `view_render`, `player_controller_handle`, `player_color_index` are optional: their absence does not block startup

<br>

## Technical features

* Rust, `edition 2021`, **zero dependencies**, `panic = "abort"` in release
* Linux layer: `libclient.so`, `mprotect`, `/proc/<pid>/maps` + `/proc/<pid>/mem`
* Signature scanner with wildcard bytes and three resolution operations
* VMT hook with a table copy; installed from a separate thread, atomic on x86
* Tick in the game thread via `OnRenderStart` + polling fallback
* `Snapshot` is separate from features: `Game` reads memory, features only update `Frame`
* Menu is a process-owned X11 window with a software rasterizer
* `INSERT` — SDL `GetKeyboardState` + passive X11 grab (works with game focus)
* `Renderer` / `DrawList` know nothing about GPU and have no in-game backend yet
* `vibekill-diag` reuses the same scanner as the runtime
* CI: `.github/workflows/rust.yml` (Linux test + build)
* Game files are never touched — everything happens in process memory

## Maybe soon

* **Combat**:
    * Trigget Bot
    * RCS
* **HUD**:
    * (osiris features)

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
│   ├── lib.rs              # crate root, module list
│   ├── entry.rs            # .init_array (not in vibekill-diag)
│   ├── runtime.rs          # startup, game-thread tick, polling fallback
│   ├── render_hook.rs      # VMT hook CViewRender::OnRenderStart
│   ├── platform/           # Linux: modules, memory, page protection
│   ├── pattern/            # pattern parser/scanner, PatternSpec, Diagnostics
│   ├── cs2/                # constants, Offsets, signatures
│   ├── game/               # world reading, world-to-screen
│   ├── features/           # BombTimer, PlantAlert, Esp, ModelGlow, OutlineGlow
│   ├── config/             # Config, GlowSettings, ConfigStore
│   ├── overlay.rs          # Renderer, OverlayRenderer, DrawList
│   ├── logging.rs          # file log with VIBEKILL_LOG
│   ├── paths.rs            # ~/VibeKill
│   └── bin/vibekill-diag.rs  # CLI signature report
├── dumper/                 # separate crate: waits for cs2 and writes offsets.txt
├── build.rs                # reads dumper/offsets.txt and bakes offsets
├── .ai.readme              # full architecture map for agents
├── Cargo.toml
├── inject.sh               # gdb + dlopen into running cs2
├── logo.jpg
└── .github/workflows/rust.yml
```

<br>

## FAQ

<details>
<summary>Where are my configs and logs?</summary>

`~/VibeKill`: `configs/default.cfg`, `vibekill.log`. Created on first run.
If the home directory is unavailable, the config stays in memory only.

</details>

<br>

<details>
<summary>Injection fails / no effect in game</summary>

Check CS2 is fully loaded, `libclient.so` present, arch matches (x86_64). `inject.sh` needs `sudo`+`gdb`; or use `LD_PRELOAD`. `VIBEKILL_LOG=debug` shows the signature table.

</details>

<br>

<details>
<summary>Signatures are missing after a game update</summary>

Run `vibekill-diag --pid <pid>` and compare with the startup warning; update `src/cs2/patterns.rs` and restart.

</details>

<br>

<details>
<summary>Why is ESP not drawn / glow not visible?</summary>

ESP is rasterized by the full-screen X11 overlay; if missing, check `vibekill.log`. Outline glow writes to `CGlowProperty` every tick; if missing, `m_Glow` offset may be stale (rerun `vibekill-dumper`). Model glow retries until the scene-object chain resolves.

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

## License

[MIT](LICENSE). Upstream Osiris is MIT; keep the attribution.

<br>
