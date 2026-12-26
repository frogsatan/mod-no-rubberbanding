//! Verified GTA VI `1.0.2.1` (`game_scarlett_master.exe`) script natives and
//! read-only engine flags used to detect and neutralize AI rubberbanding.
//!
//! Every hash and signature below was verified directly against `1.0.2.1`
//! disassembly in `game_scarlett_master.exe`:
//! - `VEHICLE::_RACE_CLEAR_GLOBAL_RUBBER_BANDING` (`0xFDDB022B453E91AD`, RVA `0x04A8C830` -> `0x02E50910`):
//!   `() -> void`. Clears `g_bGlobalRaceRubberBandingActive` (RVA `0x0A4BBF88`),
//!   resets `g_fGlobalRubberBandParam1` (RVA `0x0A4BBF8C` = `-1.0f`), and clears
//!   all active entries in the `0x88`-stride race rubberbanding table (`0x0A4B9C6C` / `0x0A4B9C58`).
//! - `VEHICLE::_IS_LAW_ENFORCEMENT_VEHICLE` (`0x1A222320871FDED3`, RVA `0x04A89010`):
//!   `(ScriptHandle) -> bool`.
//! - `ENTITY::IS_ENTITY_A_MISSION_ENTITY` (`0xB24B442EEC7E6F09`, RVA `0x03C0D820`):
//!   `(ScriptHandle) -> bool`.
//! - `VEHICLE::DOES_VEHICLE_HAVE_STUCK_VEHICLE_CHECK` (`0x8D195A833E7B9681`, RVA `0x04A80FB0`):
//!   `(ScriptHandle) -> bool`.
//! - `VEHICLE::REMOVE_VEHICLE_STUCK_CHECK` (`0x52D51748927C61DD`, RVA `0x04A8D210`):
//!   `(ScriptHandle) -> void`.
//! - `VEHICLE::GET_VEHICLE_ESTIMATED_MAX_SPEED` (`0x6EAD60F401AD0CBB`, RVA `0x04A866B0`):
//!   `(ScriptHandle) -> f32` (m/s).
//! - `VEHICLE::SET_VEHICLE_MAX_SPEED` (`0xD264EE6C33562751`, RVA `0x04A93D30`):
//!   `(ScriptHandle, f32) -> void` (`0.0` restores uncapped handling speed).
//! - `PED::IS_PED_IN_COMBAT` (`0x9959D871B7A60E03`, RVA `0x03CD46A0`):
//!   `(ScriptHandle ped, ScriptHandle target) -> bool`.

use viper::commands::Args;
use viper::{Game, ScriptHandle};

/// `VEHICLE::SET_VEHICLE_CHEAT_POWER_INCREASE` — `(Handle, f32) -> void` (RVA `0x04A92630`).
pub const CMD_SET_VEHICLE_CHEAT_POWER_INCREASE: u64 = 0xAD41_E5E7_3182_066B;
/// `VEHICLE::_RACE_CLEAR_GLOBAL_RUBBER_BANDING` — `() -> void` (RVA `0x04A8C830`).
pub const CMD_RACE_CLEAR_GLOBAL_RUBBER_BANDING: u64 = 0xFDDB_022B_453E_91AD;
/// `VEHICLE::_IS_LAW_ENFORCEMENT_VEHICLE` — `(Handle) -> bool` (RVA `0x04A89010`).
pub const CMD_IS_LAW_ENFORCEMENT_VEHICLE: u64 = 0x1A22_2320_871F_DED3;
/// `ENTITY::IS_ENTITY_A_MISSION_ENTITY` — `(Handle) -> bool` (RVA `0x03C0D820`).
pub const CMD_IS_ENTITY_A_MISSION_ENTITY: u64 = 0xB24B_442E_EC7E_6F09;
/// `VEHICLE::DOES_VEHICLE_HAVE_STUCK_VEHICLE_CHECK` — `(Handle) -> bool` (RVA `0x04A80FB0`).
pub const CMD_DOES_VEHICLE_HAVE_STUCK_CHECK: u64 = 0x8D19_5A83_3E7B_9681;
/// `VEHICLE::REMOVE_VEHICLE_STUCK_CHECK` — `(Handle) -> void` (RVA `0x04A8D210`).
pub const CMD_REMOVE_VEHICLE_STUCK_CHECK: u64 = 0x52D5_1748_927C_61DD;
/// `VEHICLE::GET_VEHICLE_ESTIMATED_MAX_SPEED` — `(Handle) -> f32` (RVA `0x04A866B0`).
pub const CMD_GET_VEHICLE_ESTIMATED_MAX_SPEED: u64 = 0x6EAD_60F4_01AD_0CBB;
/// `VEHICLE::SET_VEHICLE_MAX_SPEED` — `(Handle, f32) -> void` (RVA `0x04A93D30`).
pub const CMD_SET_VEHICLE_MAX_SPEED: u64 = 0xD264_EE6C_3356_2751;
/// `PED::IS_PED_IN_COMBAT` — `(Handle ped, Handle target) -> bool` (RVA `0x03CD46A0`).
pub const CMD_IS_PED_IN_COMBAT: u64 = 0x9959_D871_B7A6_0E03;

/// Read-only RVA of `g_bGlobalRaceRubberBandingActive` in GTA VI `1.0.2.1`
/// (written to `1` by `_RACE_SET_GLOBAL_RUBBER_BANDING` @ `0x02E507FC` and
/// cleared to `0` by `_RACE_CLEAR_GLOBAL_RUBBER_BANDING` @ `0x02E50917`).
pub const RVA_GLOBAL_RACE_RUBBER_BANDING_ACTIVE: u32 = 0x0A4B_BF88;

/// Returns `true` if GTA VI's global race rubberbanding flag is currently active.
pub fn is_global_race_rubber_banding_active() -> bool {
    let addr = viper_rt::link::game_addr(RVA_GLOBAL_RACE_RUBBER_BANDING_ACTIVE);
    if addr == 0 {
        return false;
    }
    // SAFETY: `RVA_GLOBAL_RACE_RUBBER_BANDING_ACTIVE` is a verified 1-byte global
    // in `1.0.2.1` `.bss`/`.data`, read only inside the VIper dispatcher hook.
    unsafe { core::ptr::read_volatile(addr as *const u8) != 0 }
}

/// Resets per-frame engine torque multiplier via `SET_VEHICLE_CHEAT_POWER_INCREASE` (`1.0` = stock).
pub fn set_vehicle_cheat_power(g: &Game<'_>, veh: ScriptHandle, multiplier: f32) -> bool {
    let mut args = Args::new();
    args.handle(veh).f32(multiplier);
    // SAFETY: verified (Handle, f32) -> void native at 0x04A92630.
    unsafe { g.call_by_hash(CMD_SET_VEHICLE_CHEAT_POWER_INCREASE, &args, 0) }.is_some()
}

/// Calls `VEHICLE::_RACE_CLEAR_GLOBAL_RUBBER_BANDING` through the game's own handler.
pub fn clear_global_race_rubber_banding(g: &Game<'_>) -> bool {
    let args = Args::new();
    // SAFETY: verified 0-arg, 0-result native at 0x04A8C830.
    unsafe { g.call_by_hash(CMD_RACE_CLEAR_GLOBAL_RUBBER_BANDING, &args, 0) }.is_some()
}

/// Returns `true` if the vehicle is flagged as a law enforcement vehicle.
pub fn is_law_enforcement_vehicle(g: &Game<'_>, veh: ScriptHandle) -> bool {
    let mut args = Args::new();
    args.handle(veh);
    // SAFETY: verified (Handle) -> bool native at 0x04A89010.
    unsafe { g.call_by_hash(CMD_IS_LAW_ENFORCEMENT_VEHICLE, &args, 1) }
        .map(|r| r.bool())
        .unwrap_or(false)
}

/// Returns `true` if the entity is a script/mission/race entity.
pub fn is_mission_entity(g: &Game<'_>, ent: ScriptHandle) -> bool {
    let mut args = Args::new();
    args.handle(ent);
    // SAFETY: verified (Handle) -> bool native at 0x03C0D820.
    unsafe { g.call_by_hash(CMD_IS_ENTITY_A_MISSION_ENTITY, &args, 1) }
        .map(|r| r.bool())
        .unwrap_or(false)
}

/// Returns `true` if the vehicle has a script stuck-check (which can warp it forward).
pub fn has_stuck_vehicle_check(g: &Game<'_>, veh: ScriptHandle) -> bool {
    let mut args = Args::new();
    args.handle(veh);
    // SAFETY: verified (Handle) -> bool native at 0x04A80FB0.
    unsafe { g.call_by_hash(CMD_DOES_VEHICLE_HAVE_STUCK_CHECK, &args, 1) }
        .map(|r| r.bool())
        .unwrap_or(false)
}

/// Removes a registered stuck-check warp from `veh`.
pub fn remove_vehicle_stuck_check(g: &Game<'_>, veh: ScriptHandle) -> bool {
    let mut args = Args::new();
    args.handle(veh);
    // SAFETY: verified (Handle) -> void native at 0x04A8D210.
    unsafe { g.call_by_hash(CMD_REMOVE_VEHICLE_STUCK_CHECK, &args, 0) }.is_some()
}

/// Returns the vehicle's stock estimated maximum speed in m/s (`0.0` if unavailable).
pub fn vehicle_estimated_max_speed(g: &Game<'_>, veh: ScriptHandle) -> f32 {
    let mut args = Args::new();
    args.handle(veh);
    // SAFETY: verified (Handle) -> f32 native at 0x04A866B0.
    let spd = unsafe { g.call_by_hash(CMD_GET_VEHICLE_ESTIMATED_MAX_SPEED, &args, 1) }
        .map(|r| r.f32())
        .unwrap_or(0.0);
    if spd.is_finite() && spd > 0.0 {
        spd
    } else {
        0.0
    }
}

/// Sets a maximum speed cap on `veh` in m/s (`0.0` removes the cap).
pub fn set_vehicle_max_speed(g: &Game<'_>, veh: ScriptHandle, speed_mps: f32) -> bool {
    let mut args = Args::new();
    args.handle(veh).f32(speed_mps);
    // SAFETY: verified (Handle, f32) -> void native at 0x04A93D30.
    unsafe { g.call_by_hash(CMD_SET_VEHICLE_MAX_SPEED, &args, 0) }.is_some()
}

/// Returns `true` if `ped` is actively in combat with `target`.
pub fn is_ped_in_combat(g: &Game<'_>, ped: ScriptHandle, target: ScriptHandle) -> bool {
    let mut args = Args::new();
    args.handle(ped).handle(target);
    // SAFETY: verified (Handle, Handle) -> bool native at 0x03CD46A0.
    unsafe { g.call_by_hash(CMD_IS_PED_IN_COMBAT, &args, 1) }
        .map(|r| r.bool())
        .unwrap_or(false)
}
