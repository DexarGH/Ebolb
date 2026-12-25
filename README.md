<div align="center">

<p>
  <img src="logo/logo_mini.webp" width="380" alt="ebolb logo">
</p>

# EBOLB (closed temporarily for technical reasons)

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
> ebolb writes to the game process memory and runs in the game thread. Server-side anticheats may detect and ban it — use only on your own / test servers where you accept the consequences.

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

ebolb is built on top of [**Osiris**](https://github.com/danielkrupinski/Osiris), the original C++ CS2 internal (base architecture, signatures, offsets).

Many ready-made solutions were taken from [**deadlocked**](https://github.com/avitran0/deadlocked) (the `rust` branch).

Special thanks [**LinusWare**](https://www.linusware.org/)

## Quick Start

**1. Build**

```bash
cargo build --release
```

Produces:

```
target/release/libebolb.so       # Linux
target/release/ebolb-diag        # CLI signature report
```

**2. Start CS2 and wait until the client module is fully loaded**

**3. Inject**

```bash
./inject.sh
```

**4. Open menu on 'Insert'**

<br>

## Build from Source

Prerequisites:

* **Rust stable** (edition 2021)
* **Linux x86_64** — Windows is not supported

```bash
cargo test                 
cargo build --release
```

<br>

## Injection & Diagnostics

`inject.sh` — thin wrapper around `gdb`:

| Command | Description |
|---------|-------------|
| `./inject.sh` | Find `cs2` via `pidof` and `dlopen` the library |
| `./target/release/ebolb-diag --pid <pid>` | Report on every client signature in another process |
| `./target/release/ebolb-diag --pid <pid> --all` | Scan every catalog module (client, scenesystem, panorama, schemasystem, particles) |
| `./target/release/ebolb-diag --pid <pid> --all --json` | Same, JSON for scripts |
| `./target/release/ebolb-diag --list` | Print the full signature catalog and fallback offsets without attaching |
| `./target/release/ebolb-diag --pid <pid> --json` | Same, JSON for scripts |
| `EBOLB_DIAG=1 ./target/release/ebolb-diag --self --module libc.so.6` | Smoke-test the read mechanism |

`ebolb-diag` exit codes: `0` — all signatures found, `2` — some missing, `1` — argument/read error. Reading another process requires the same user and ptrace permissions (`kernel.yama.ptrace_scope`).

<br>

## Offsets Dumper

`dumper/` is a separate crate that waits for `cs2`, scans every signature in `cs2::catalog` across all loaded modules and writes `dumper/offsets.txt` (RVA addresses plus the per-module signature report).

```bash
cd dumper
cargo build --release
./target/release/ebolb-dumper            # wait for cs2 and dump
./target/release/ebolb-dumper --pid 123 # or a specific process
./target/release/ebolb-dumper --timeout 300 --output /tmp/offsets.txt
```

`build.rs` bakes `dumper/offsets.txt` into the binary; runtime uses the baked table and falls back to scanning if missing. Rerun the dumper after a game update.

<br>

## Features

* Combat
  * Aim Bot - im bot
  * Trigger Bot - fires when an enemy is in the crosshairs
  * RCS - compensates for recoil
* HUD
  * Bomb HUD - shows information about the bomb
  * FOV Circle - shows the circle where the aimbot operates
  * Game Info - shows game information
  * Spectator List - oooooo ghosts
  * Killfeed Saver - saves your killfeed until the next round
  * Debug - you don’t need this.
* World
  * Night Mode - kind of beautiful, I guess
* ESP
  * Player ESP - draws an arrow on the screen
  * Chams - shine
* Misc
  * Auto Bhop + Auto Strafe - bouncy boy, airborne strafing
  * Grenade Predict - trajectory, landing icon and fuse timer; keeps the practice PiP preview on

<br>

## Maybe soon
* **HUD**:
    * (osiris features)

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
│   ├── lib.rs              # crate root, module list
│   ├── entry.rs            # .init_array (not in ebolb-diag)
│   ├── runtime.rs          # startup, game-thread tick, polling fallback
│   ├── core/               # build/logging/paths/hooks/platform/pattern/render hook
│   ├── cs2/                # constants, Offsets, signatures, ABI
│   ├── game/               # world reading, W2S, dump, lighting
│   │   └── control/        # view angles + single CreateMove hook
│   ├── features/           # combat/esp/hud/world/misc by menu tab
│   ├── ui/                 # egui menu/ESP, Panorama HUD, input
│   ├── world/              # geometry, BVH, map, VPK
│   ├── config/             # Config, settings, ConfigStore
│   └── bin/ebolb-diag.rs   # CLI signature report
├── dumper/                 # separate crate: waits for cs2 and writes offsets.txt
├── build.rs                # reads dumper/offsets.txt and bakes offsets
├── .ai.readme              # full architecture map for agents
├── Cargo.toml
├── inject.sh               # gdb + dlopen into running cs2
├── logo/                   # logo.png, logo_mini.webp
└── .github/workflows/rust.yml
```

<br>

## FAQ

<details>
<summary>Where are my configs and logs?</summary>

`~/ebolb`: `configs/*.cfg` (the settings menu switches and creates profiles),
`ebolb.log`. Created on first run. If the home directory is unavailable, the
config stays in memory only.

</details>

<br>

<details>
<summary>Injection fails / no effect in game</summary>

Check CS2 is fully loaded, `libclient.so` present, arch matches (x86_64). `inject.sh` needs `sudo`+`gdb`.

</details>

<br>

<details>
<summary>Signatures are missing after a game update</summary>

Run `ebolb-diag --pid <pid>` and compare with the startup warning; update `src/cs2/patterns.rs` and restart.

</details>

<br>

<details>
<summary>Why are ESP or chams not visible?</summary>

The player ESP and menu are drawn by the egui Vulkan overlay; the HUD is drawn by Panorama. If ESP is missing, check `ebolb.log` for `egui:` lines. Chams patches the `DrawArray` entry in `libscenesystem.so` and creates native materials through `libmaterialsystem2.so`; a healthy start logs `chams: DrawArray hooked at ...` and `chams: patched DrawArray vtable entry ...`. If it logs `LoadKV3 failed` or `CreateMaterial failed`, the style material could not be built. Every chams style, including `texture`, uses its own generated material; `Invisible (through walls)` uses the through-wall variant.

</details>

<br>

<details>
<summary>Does it modify my game installation?</summary>

No game files are written. Runtime reads/writes process memory only; configs
and logs live in `ebolb`. There is no clean runtime unload — restart the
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
Panorama UI work and translations of this README.

### Parts of the code are taken from:

- **Osiris** (original C++ project) — base architecture, signatures, offsets, glow logic, RGB colours
- **deadlocked** (`rust` branch) — live `VPhysWorld` BVH, map/BVH pipeline, per-bone visibility

## License

[MIT](LICENSE). Upstream Osiris is MIT; keep the attribution.

<br>
