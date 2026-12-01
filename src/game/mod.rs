//! Reads the CS2 world through the offsets resolved from signatures.
//!
//! Everything here runs inside the game process, so addresses are dereferenced
//! directly. Global pointers are null-checked, and every pointer read out of
//! game data (chunks, identities, entities, the C4) is first checked against
//! [`platform::readable_ranges`]: a stale pointer or a layout change after a
//! game update used to raise SIGSEGV and make the game dump core for minutes.

pub mod w2s;

use crate::cs2::{self, Offsets};
use crate::platform;

pub type Matrix = [[f32; 4]; 4];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Clone, Debug)]
pub struct Player {
    pub entity_index: u32,
    /// Address of the player's `C_BaseEntity` (used by glow consumers).
    pub entity: usize,
    pub health: i32,
    pub team: u8,
    pub position: Option<Vec3>,
    pub is_local: bool,
    /// `None` when the local player's team could not be read.
    pub is_enemy: Option<bool>,
    /// Competitive teammate color (`0..5`) of the owning controller.
    /// `None` when the optional signatures are missing or the value is invalid.
    pub player_color_index: Option<u8>,
}

#[derive(Clone, Debug)]
pub struct Bomb {
    pub ticking: bool,
    pub blow_time: f32,
    pub defuse_end: Option<f32>,
    pub defusing: bool,
    pub bombsite: i32,
}

#[derive(Clone, Debug)]
pub struct CarriedC4 {
    pub arming_end: f32,
    pub time_to_arming_end: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub curtime: f32,
    pub in_game: bool,
    pub local_pawn: Option<usize>,
    pub local_team: Option<u8>,
    pub players: Vec<Player>,
    pub bomb: Option<Bomb>,
    pub carried_c4: Option<CarriedC4>,
    pub view_matrix: Option<Matrix>,
}

pub struct Game<'offsets> {
    pub offsets: &'offsets Offsets,
    /// True when this runs on the game's own thread (the `CViewRender` hook).
    ///
    /// `C_BaseEntity` helpers such as
    /// `GetAbsOrigin` may only be called there: from a foreign thread they race
    /// with the engine while it updates the same scene node, which locks the
    /// game up (the polling thread froze CS2 on its first tick).
    pub game_thread: bool,
}

/// Largest span of an entity we touch, starting at its `C_BaseEntity`
/// pointer. Every dereference below is checked against the process mapping
/// first: game pointers can be stale or follow a layout that changed with an
/// update, and a bad one must be skipped instead of faulting the game.
const ENTITY_READ_SPAN: usize = 0x1800;

fn add(base: usize, offset: i32) -> Option<usize> {
    let address = base as i64 + offset as i64;
    if address <= 0 {
        None
    } else {
        Some(address as usize)
    }
}

impl<'offsets> Game<'offsets> {
    /// True when `[address, address + len)` is mapped readable.
    fn readable(&self, address: usize, len: usize) -> bool {
        platform::contains_readable(&platform::readable_ranges(), address, len)
    }

    pub unsafe fn curtime(&self) -> Option<f32> {
        let global_vars = platform::read_ptr(self.offsets.global_vars)?;
        let address = global_vars + cs2::GLOBAL_VARS_CURTIME;
        if !self.readable(address, std::mem::size_of::<f32>()) {
            return None;
        }
        platform::read::<f32>(address)
    }

    /// Current world-to-projection matrix.
    ///
    /// The scanned global holds the `Matrix` **inline**: the engine's own
    /// world-to-screen reads `m[0][0..3]`, `m[1][0..3]`, ... straight from that
    /// address, and a getter simply returns `&global`. Dereferencing it as a
    /// pointer (the previous code) produced an unreadable address, so the
    /// matrix was always `None` and nothing could be projected.
    pub unsafe fn view_matrix(&self) -> Option<Matrix> {
        let address = self.offsets.world_to_projection;
        if !self.readable(address, std::mem::size_of::<Matrix>()) {
            return None;
        }
        platform::read::<Matrix>(address)
    }

    pub unsafe fn local_controller(&self) -> Option<usize> {
        platform::read_ptr(self.offsets.local_player_controller)
    }

    pub unsafe fn entity_system(&self) -> Option<usize> {
        platform::read_ptr(self.offsets.entity_system)
    }

    /// Address of the chunk table (`CEntityIdentity* chunks[64]`).
    ///
    /// `CGameEntitySystem` keeps the table **inline** at `entity_list` (the
    /// constructor stores its vtable at `+0` and zeroes 64 chunk pointers
    /// starting at `+0x10` with `rep stos`), so this is `system + offset` and
    /// not a pointer dereference. Treating the field as a pointer read
    /// `chunks[0]` as if it were the list object and made every lookup fail.
    pub unsafe fn entity_list(&self) -> Option<usize> {
        let system = self.entity_system()?;
        add(system, self.offsets.entity_list)
    }

    /// Resolves an entity handle (`CEntityHandle::value & 0x7FFF`) through
    /// the entity chunks.
    pub unsafe fn entity_from_handle(&self, handle: u32) -> Option<usize> {
        let index = (handle & 0x7FFF) as usize;
        if index == 0 || index >= 0x7FFF {
            return None;
        }

        let chunk_index = index / cs2::IDENTITIES_PER_CHUNK;
        if chunk_index >= cs2::ENTITY_CHUNKS {
            return None;
        }

        let list = self.entity_list()?;
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return None;
        }

        let chunk = platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>())?;
        if !platform::contains_readable(
            &readable,
            chunk,
            cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
        ) {
            return None;
        }

        let identity = chunk + (index % cs2::IDENTITIES_PER_CHUNK) * cs2::ENTITY_IDENTITY_SIZE;
        let found_handle = platform::read::<u32>(identity + cs2::IDENTITY_HANDLE)?;
        if found_handle != handle {
            return None;
        }

        let entity = platform::read_ptr(identity + cs2::IDENTITY_ENTITY)?;
        if !platform::contains_readable(&readable, entity, ENTITY_READ_SPAN) {
            return None;
        }
        Some(entity)
    }

    pub unsafe fn local_pawn(&self) -> Option<usize> {
        let controller = self.local_controller()?;
        let handle = platform::read::<u32>(add(controller, self.offsets.pawn_handle)?)?;
        self.entity_from_handle(handle)
    }

    /// `C_BaseEntity::m_CBodyComponent` (disassembled from the scanned
    /// `abs_origin`: `mov 0x4a0(%rdi), %rbx`).
    const BODY_COMPONENT_OFFSET: i32 = 0x4a0;
    /// `CBodyComponent` field the same function returns a pointer to
    /// (`lea 0xc8(%rbx), %rax`), i.e. the absolute origin `Vec3`.
    const BODY_ORIGIN_OFFSET: i32 = 0xc8;

    /// Player position: the engine helper on the game thread, a plain memory
    /// read elsewhere.
    ///
    /// The polling thread must not call game code, but `GetAbsOrigin` only
    /// dereferences `entity + 0x4a0` and returns `body + 0xc8` (confirmed by
    /// disassembling it), so the same bytes can be read directly. That keeps
    /// ESP/glow working even when the render hook is not installed.
    unsafe fn origin(&self, entity: usize) -> Option<Vec3> {
        if self.game_thread {
            if let Some(origin) = self.abs_origin(entity) {
                return Some(origin);
            }
        }
        self.body_origin(entity)
    }

    unsafe fn body_origin(&self, entity: usize) -> Option<Vec3> {
        let body = platform::read_ptr(add(entity, Self::BODY_COMPONENT_OFFSET)?)?;
        let address = add(body, Self::BODY_ORIGIN_OFFSET)?;
        if !self.readable(address, std::mem::size_of::<Vec3>()) {
            return None;
        }
        let origin = platform::read::<Vec3>(address)?;
        let sane = origin.x.is_finite()
            && origin.y.is_finite()
            && origin.z.is_finite()
            && origin.x.abs() < 65_536.0
            && origin.y.abs() < 65_536.0
            && origin.z.abs() < 65_536.0;
        sane.then_some(origin)
    }

    unsafe fn abs_origin(&self, entity: usize) -> Option<Vec3> {
        if self.offsets.abs_origin == 0 || !self.game_thread {
            return None;
        }
        let get_abs_origin: unsafe extern "C" fn(usize) -> *const Vec3 =
            std::mem::transmute(self.offsets.abs_origin);
        let position = get_abs_origin(entity) as usize;
        // The helper returns `&scene_node->m_vecAbsOrigin`; validate it before
        // dereferencing, a stale entity would otherwise fault the game.
        if !platform::contains_readable(
            &platform::readable_ranges(),
            position,
            std::mem::size_of::<Vec3>(),
        ) {
            return None;
        }
        Some(std::ptr::read_unaligned(position as *const Vec3))
    }

    unsafe fn player_color_index(&self, pawn: usize) -> Option<u8> {
        if self.offsets.player_controller_handle == 0 || self.offsets.player_color_index == 0 {
            return None;
        }

        let handle = platform::read::<u32>(add(pawn, self.offsets.player_controller_handle)?)?;
        let controller = self.entity_from_handle(handle)?;
        let index = platform::read::<i32>(add(controller, self.offsets.player_color_index)?)?;
        if (0..cs2::PLAYER_COLOR_COUNT as i32).contains(&index) {
            Some(index as u8)
        } else {
            None
        }
    }

    unsafe fn bomb(&self) -> Option<Bomb> {
        let c4 = platform::read_ptr(self.offsets.planted_c4)?;
        if !platform::contains_readable(&platform::readable_ranges(), c4, ENTITY_READ_SPAN) {
            return None;
        }

        let ticking = platform::read::<u8>(add(c4, self.offsets.bomb_ticking)?)? != 0;
        let blow_time = platform::read::<f32>(add(c4, self.offsets.bomb_blow_time)?)?;
        let defuser = platform::read::<u32>(add(c4, self.offsets.bomb_defuser)?)?;
        let defuse_end = platform::read::<f32>(add(c4, self.offsets.bomb_defuse_end)?)?;
        let bombsite = platform::read::<i32>(add(c4, self.offsets.bomb_site)?)?;

        let defusing = defuser != 0 && defuser != cs2::INVALID_ENTITY_HANDLE;
        let defuse_end =
            (defusing && defuse_end > 0.0 && defuse_end.is_finite()).then_some(defuse_end);

        Some(Bomb {
            ticking,
            blow_time,
            defuse_end,
            defusing,
            bombsite,
        })
    }

    unsafe fn carried_c4(&self, pawn: usize, curtime: f32) -> Option<CarriedC4> {
        if self.offsets.active_weapon == 0 {
            return None;
        }
        let weapon_services = platform::read_ptr(add(pawn, self.offsets.weapon_services)?)?;
        let handle = platform::read::<u32>(add(weapon_services, self.offsets.active_weapon)?)?;
        let weapon = self.entity_from_handle(handle)?;

        let _is_planting = platform::read::<u8>(add(weapon, self.offsets.c4_planting)?)? != 0;
        let arming_end = platform::read::<f32>(add(weapon, self.offsets.c4_arming_end)?)?;
        let time_to_arming_end = arming_end - curtime;

        // Planting takes ~3.4 s; a value outside this window means the active
        // weapon is not a C4 or the fields moved.
        if (0.0..10.0).contains(&time_to_arming_end) {
            Some(CarriedC4 {
                arming_end,
                time_to_arming_end,
            })
        } else {
            None
        }
    }

    /// Diagnostic walk over the entity chunks.
    ///
    /// Logged at debug level while no player can be found, so a broken chain
    /// (null entity system, unreadable chunks, offsets that no longer match the
    /// class layout) shows up in `osiris.log` instead of an empty snapshot with
    /// no explanation.
    pub unsafe fn entity_walk_report(&self) -> String {
        let Some(system) = self.entity_system() else {
            return "entity_system: null".to_owned();
        };
        let Some(list) = self.entity_list() else {
            return format!("entity_system={system:#x} list: null");
        };
        let readable = platform::readable_ranges();
        let mut chunks = 0usize;
        let mut identities = 0usize;
        let mut readable_entities = 0usize;
        let mut player_like = 0usize;
        let mut samples: Vec<String> = Vec::new();

        for chunk_index in 0..cs2::ENTITY_CHUNKS {
            let Some(chunk) =
                platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>())
            else {
                continue;
            };
            if !platform::contains_readable(
                &readable,
                chunk,
                cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
            ) {
                continue;
            }
            chunks += 1;

            for index_in_chunk in 0..cs2::IDENTITIES_PER_CHUNK {
                let identity = chunk + index_in_chunk * cs2::ENTITY_IDENTITY_SIZE;
                let Some(entity) = platform::read_ptr(identity + cs2::IDENTITY_ENTITY) else {
                    continue;
                };
                identities += 1;
                if !platform::contains_readable(&readable, entity, ENTITY_READ_SPAN) {
                    continue;
                }
                readable_entities += 1;

                let handle = platform::read::<u32>(identity + cs2::IDENTITY_HANDLE).unwrap_or(0);
                let health = platform::read::<i32>(entity + self.offsets.health as usize);
                let team = platform::read::<u8>(entity + self.offsets.team as usize);
                let life = platform::read::<u8>(entity + self.offsets.life_state as usize);
                if let (Some(health), Some(team), Some(life)) = (health, team, life) {
                    if (1..=100).contains(&health) && life == 0 && (2..=3).contains(&team) {
                        player_like += 1;
                    }
                    if samples.len() < 6 {
                        samples.push(format!(
                            "{handle:#x}: hp={health} team={team} life={life}"
                        ));
                    }
                }
            }
        }

        format!(
            "entity_system={system:#x} list={list:#x} chunks={chunks} identities={identities} \
             readable={readable_entities} player_like={player_like} samples=[{}]",
            samples.join("; ")
        )
    }

    unsafe fn players(&self, local_pawn: Option<usize>) -> Vec<Player> {
        let mut players = Vec::with_capacity(16);
        let local_team =
            local_pawn.and_then(|pawn| platform::read::<u8>(add(pawn, self.offsets.team)?));
        let Some(list) = self.entity_list() else {
            return players;
        };
        let readable = platform::readable_ranges();
        if !platform::contains_readable(
            &readable,
            list,
            cs2::ENTITY_CHUNKS * std::mem::size_of::<usize>(),
        ) {
            return players;
        }

        for chunk_index in 0..cs2::ENTITY_CHUNKS {
            let chunk =
                match platform::read::<usize>(list + chunk_index * std::mem::size_of::<usize>()) {
                    Some(chunk)
                        if platform::contains_readable(
                            &readable,
                            chunk,
                            cs2::IDENTITIES_PER_CHUNK * cs2::ENTITY_IDENTITY_SIZE,
                        ) =>
                    {
                        chunk
                    }
                    _ => continue,
                };

            for index_in_chunk in 0..cs2::IDENTITIES_PER_CHUNK {
                let identity = chunk + index_in_chunk * cs2::ENTITY_IDENTITY_SIZE;
                let Some(entity) = platform::read_ptr(identity + cs2::IDENTITY_ENTITY) else {
                    continue;
                };
                if !platform::contains_readable(&readable, entity, ENTITY_READ_SPAN) {
                    continue;
                }
                let Some(handle) = platform::read::<u32>(identity + cs2::IDENTITY_HANDLE) else {
                    continue;
                };

                let Some(health_address) = add(entity, self.offsets.health) else {
                    continue;
                };
                let Some(team_address) = add(entity, self.offsets.team) else {
                    continue;
                };
                let Some(life_state_address) = add(entity, self.offsets.life_state) else {
                    continue;
                };

                let Some(health) = platform::read::<i32>(health_address) else {
                    continue;
                };
                let Some(team) = platform::read::<u8>(team_address) else {
                    continue;
                };
                let Some(life_state) = platform::read::<u8>(life_state_address) else {
                    continue;
                };

                // Heuristic player filter: alive, on T/CT, with sane health.
                if !(1..=100).contains(&health) || life_state != 0 || !(2..=3).contains(&team) {
                    continue;
                }

                players.push(Player {
                    entity_index: handle & 0x7FFF,
                    entity,
                    health,
                    team,
                    position: self.origin(entity),
                    is_local: local_pawn == Some(entity),
                    is_enemy: local_team.map(|local_team| local_team != team),
                    player_color_index: self.player_color_index(entity),
                });
            }
        }

        players
    }

    pub unsafe fn snapshot(&self) -> Snapshot {
        let curtime = self.curtime().unwrap_or(0.0);
        let local_pawn = self.local_pawn();
        let local_team =
            local_pawn.and_then(|pawn| platform::read::<u8>(add(pawn, self.offsets.team)?));
        let players = self.players(local_pawn);

        Snapshot {
            curtime,
            in_game: curtime > 0.0 && (local_pawn.is_some() || !players.is_empty()),
            local_pawn,
            local_team,
            players,
            bomb: self.bomb(),
            carried_c4: local_pawn.and_then(|pawn| self.carried_c4(pawn, curtime)),
            view_matrix: self.view_matrix(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_handles_offsets() {
        assert_eq!(add(0x1000, 0x20), Some(0x1020));
        assert_eq!(add(10, -20), None);
    }
}
