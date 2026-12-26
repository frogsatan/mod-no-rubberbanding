//! Pure, `#![no_std]` rubberbanding & catchup-teleport detection logic.
//!
//! Separated from live game calls so every classification rule, physics bound,
//! safety guard, and anti-spam heuristic is covered by deterministic unit tests.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use viper::Vec3;

use crate::config::Config;

/// Minimum `MODIFY_VEHICLE_TOP_SPEED` percent considered an artificial catchup boost.
/// Negative values (engine damage / limp mode) and tiny floating-point noise are ignored.
pub const BOOST_POWER_PCT_THRESHOLD: f32 = 0.5;

/// Generous margin over stock `GET_VEHICLE_ESTIMATED_MAX_SPEED` before a speed surge
/// is treated as artificial rubberbanding (allows downhill momentum & drafting).
pub const MAX_SPEED_OVERSHOOT_FACTOR: f32 = 1.12;

/// Target cap factor applied when clamping an AI rubberband speed surge.
pub const MAX_SPEED_CAP_FACTOR: f32 = 1.05;

/// Minimum plausible stock top speed (m/s) before applying speed-cap clamping
/// (avoids clamping bicycles, golf carts, or invalid 0.0 handling reads).
pub const MIN_VALID_EST_MAX_SPEED_MPS: f32 = 12.0;

/// Player displacement (meters in one tick) that indicates the player themselves
/// teleported (fast travel, mission start, trainer warp) and invalidates baselines.
pub const PLAYER_TELEPORT_RESET_M: f32 = 35.0;

/// Maximum tick gap (ms) before baselines reset (pause menu, loading screen, alt-tab).
pub const MAX_CONTINUOUS_TICK_MS: u32 = 1_000;

/// Minimum consecutive ticks a vehicle must be observed before teleport checks engage
/// (guarantees initial spawns and streaming-in vehicles are NEVER reverted).
pub const MIN_SEEN_TICKS_FOR_WARP_CHECK: u32 = 3;

/// Minimum discontinuous horizontal jump (meters) required to classify a teleport.
pub const MIN_TELEPORT_JUMP_M: f32 = 35.0;

/// Extra physics buffer (meters) added to `max_speed * dt` to prevent false positives
/// from explosions, high-speed collisions, or frame-time jitter.
pub const TELEPORT_PHYSICS_BUFFER_M: f32 = 18.0;

/// Distance (meters) within which an AI warp toward/ahead of the player counts as catchup.
pub const CATCHUP_WARP_ZONE_M: f32 = 220.0;

/// Minimum reduction in distance-to-player (meters) that confirms a catchup warp.
pub const CATCHUP_APPROACH_DELTA_M: f32 = 10.0;

/// Maximum consecutive warp reversions allowed for the same vehicle within
/// `WARP_LOOP_WINDOW_MS` before yielding to a mandatory scripted mission set-piece.
pub const MAX_REVERTS_PER_WINDOW: u32 = 5;
pub const WARP_LOOP_WINDOW_MS: u32 = 2_000;

/// Minimum interval (ms) between debug log lines for the same vehicle.
pub const LOG_COOLDOWN_MS: u32 = 1_500;

/// High-level scope bucket for an AI vehicle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VehicleScope {
    Police,
    RaceMission,
    OtherPursuer,
    Ambient,
}

/// Raw signals collected for a single AI vehicle on the current tick.
#[derive(Clone, Copy, Debug)]
pub struct VehicleSignals {
    pub is_law: bool,
    pub is_mission: bool,
    pub driver_in_combat: bool,
    pub power_percent: f32,
    pub dist_to_player_m: f32,
}

/// Classifies an AI vehicle into its scope bucket.
pub fn classify_vehicle(sig: VehicleSignals) -> VehicleScope {
    if sig.is_law {
        return VehicleScope::Police;
    }
    if sig.is_mission {
        return VehicleScope::RaceMission;
    }
    if sig.driver_in_combat
        || (sig.power_percent > BOOST_POWER_PCT_THRESHOLD && sig.dist_to_player_m <= 300.0)
    {
        return VehicleScope::OtherPursuer;
    }
    VehicleScope::Ambient
}

/// Returns `true` if `scope` is currently enabled by `cfg`.
pub const fn scope_enabled(cfg: &Config, scope: VehicleScope) -> bool {
    match scope {
        VehicleScope::Police => cfg.scope_police,
        VehicleScope::RaceMission => cfg.scope_races_missions,
        VehicleScope::OtherPursuer => cfg.scope_other_pursuers,
        VehicleScope::Ambient => false,
    }
}

/// Decision for neutralizing speed/cheat-power catchup on one AI vehicle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpeedNeutralizePlan {
    /// Reset `MODIFY_VEHICLE_TOP_SPEED` back to `0.0%`.
    pub reset_power_percent: bool,
    /// Reset per-frame `SET_VEHICLE_CHEAT_POWER_INCREASE` back to `1.0`.
    pub reset_cheat_power: bool,
    /// Optional clamped velocity vector if the vehicle surged above its stock top speed.
    pub clamp_velocity: Option<Vec3>,
    /// Optional `SET_VEHICLE_MAX_SPEED` cap (m/s) to apply.
    pub apply_max_speed_cap: Option<f32>,
    /// Whether this tick detected an active rubberband boost (for telemetry).
    pub detected_boost: bool,
}

/// Computes what speed/cheat-power neutralization to apply to an in-scope AI vehicle.
pub fn evaluate_speed_neutralize(
    power_percent: f32,
    est_max_speed_mps: f32,
    vel: Vec3,
) -> SpeedNeutralizePlan {
    let reset_power_percent =
        power_percent.is_finite() && power_percent > BOOST_POWER_PCT_THRESHOLD;

    let mut clamp_velocity = None;
    let mut apply_max_speed_cap = None;
    let mut speed_surge = false;

    if est_max_speed_mps.is_finite() && est_max_speed_mps >= MIN_VALID_EST_MAX_SPEED_MPS {
        let cap_mps = est_max_speed_mps * MAX_SPEED_CAP_FACTOR;
        apply_max_speed_cap = Some(cap_mps);

        let horiz_speed = hypot2d(vel.x, vel.y);
        let surge_limit = est_max_speed_mps * MAX_SPEED_OVERSHOOT_FACTOR;
        if horiz_speed > surge_limit && horiz_speed > 0.001 {
            let scale = cap_mps / horiz_speed;
            clamp_velocity = Some(Vec3::new(vel.x * scale, vel.y * scale, vel.z));
            speed_surge = true;
        }
    }

    SpeedNeutralizePlan {
        reset_power_percent,
        reset_cheat_power: true,
        clamp_velocity,
        apply_max_speed_cap,
        detected_boost: reset_power_percent || speed_surge,
    }
}

/// Snapshot of a tracked AI vehicle across ticks for catchup-teleport detection.
#[derive(Clone, Copy, Debug)]
pub struct TrackedVehicle {
    pub addr: usize,
    pub model_hash: u64,
    pub last_pos: Vec3,
    pub last_heading: f32,
    pub last_vel: Vec3,
    pub last_speed_mps: f32,
    pub last_dist_to_player: f32,
    pub seen_ticks: u32,
    pub last_seen_gen: u64,
    pub revert_window_start_ms: u32,
    pub reverts_in_window: u32,
    pub last_log_ms: Option<u32>,
    pub max_speed_capped: bool,
}

/// Result of evaluating a vehicle's position change for catchup teleportation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WarpVerdict {
    /// Normal movement or initial baseline established.
    Normal,
    /// Catchup teleport detected — revert to the returned legitimate pose.
    Revert {
        pos: Vec3,
        heading: f32,
        vel: Vec3,
        jump_m: f32,
        should_log: bool,
    },
    /// Repeated forced script warps (likely a mandatory mission set-piece); baseline accepted.
    YieldedToScript { jump_m: f32, should_log: bool },
}

/// Live telemetry counters shown in the menu and written to the log.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModStats {
    pub boosts_blocked: u64,
    pub global_race_clears: u64,
    pub stuck_warps_removed: u64,
    pub teleports_blocked: u64,
    pub tracked_vehicles: usize,
    pub active_in_scope: usize,
}

impl ModStats {
    pub fn reset(&mut self) {
        self.boosts_blocked = 0;
        self.global_race_clears = 0;
        self.stuck_warps_removed = 0;
        self.teleports_blocked = 0;
    }

    /// Compact single-line summary for the in-game menu status row.
    pub fn summary_line(&self) -> String {
        let total_boosts = self.boosts_blocked + self.global_race_clears;
        let total_warps = self.teleports_blocked + self.stuck_warps_removed;
        format!(
            "Boosts: {} | Warps: {} | AI: {}",
            total_boosts, total_warps, self.active_in_scope
        )
    }
}

/// Stateful tracker for AI vehicles, player teleport resets, and cutscene resets.
pub struct TeleportTracker {
    entries: Vec<TrackedVehicle>,
    last_player_pos: Option<Vec3>,
    last_game_ms: Option<u32>,
    generation: u64,
}

impl Default for TeleportTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl TeleportTracker {
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
            last_player_pos: None,
            last_game_ms: None,
            generation: 0,
        }
    }

    /// Clears all tracked baselines (called on cutscene, pause, loading, or player teleport).
    pub fn reset_baselines(&mut self) {
        self.entries.clear();
        self.last_player_pos = None;
        self.last_game_ms = None;
    }

    /// Returns the number of currently tracked vehicles.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Advances the tracker for a new tick. Returns `Some(dt_s)` if continuous
    /// gameplay is active, or `None` if baselines were reset (pause, cutscene,
    /// or player teleport) and teleport checks should be skipped this tick.
    pub fn begin_tick(
        &mut self,
        now_ms: u32,
        player_pos: Vec3,
        cutscene_active: bool,
    ) -> Option<f32> {
        self.generation = self.generation.wrapping_add(1);

        if cutscene_active {
            self.reset_baselines();
            return None;
        }

        let prev_ms = match self.last_game_ms {
            Some(ms) => ms,
            None => {
                self.last_game_ms = Some(now_ms);
                self.last_player_pos = Some(player_pos);
                return None;
            }
        };

        let dt_ms = now_ms.wrapping_sub(prev_ms);
        if dt_ms == 0 || dt_ms > MAX_CONTINUOUS_TICK_MS {
            self.reset_baselines();
            self.last_game_ms = Some(now_ms);
            self.last_player_pos = Some(player_pos);
            return None;
        }

        if let Some(prev_p) = self.last_player_pos {
            let player_jump = dist2d(prev_p, player_pos);
            if player_jump > PLAYER_TELEPORT_RESET_M {
                self.reset_baselines();
                self.last_game_ms = Some(now_ms);
                self.last_player_pos = Some(player_pos);
                return None;
            }
        }

        self.last_game_ms = Some(now_ms);
        self.last_player_pos = Some(player_pos);
        Some(dt_ms as f32 / 1000.0)
    }

    /// Marks whether a tracked vehicle currently has a `SET_VEHICLE_MAX_SPEED` cap applied.
    pub fn mark_max_speed_capped(&mut self, addr: usize, capped: bool) {
        if let Some(e) = self.entries.iter_mut().find(|e| e.addr == addr) {
            e.max_speed_capped = capped;
        }
    }

    /// Returns addresses of all tracked vehicles that currently have a max-speed cap applied.
    pub fn capped_vehicle_addrs(&self) -> Vec<usize> {
        self.entries
            .iter()
            .filter(|e| e.max_speed_capped)
            .map(|e| e.addr)
            .collect()
    }

    /// Updates or inserts a vehicle and evaluates whether it performed a catchup teleport.
    #[allow(clippy::too_many_arguments)]
    pub fn update_vehicle(
        &mut self,
        addr: usize,
        model_hash: u64,
        pos: Vec3,
        heading: f32,
        vel: Vec3,
        est_max_speed_mps: f32,
        dist_to_player: f32,
        dt_s: Option<f32>,
        now_ms: u32,
        check_teleport: bool,
    ) -> WarpVerdict {
        let cur_speed = hypot2d(vel.x, vel.y);
        let gen = self.generation;

        if let Some(entry) = self.entries.iter_mut().find(|e| e.addr == addr) {
            // If the slot address was reused by a different vehicle model, reset baseline.
            if entry.model_hash != model_hash {
                entry.model_hash = model_hash;
                entry.last_pos = pos;
                entry.last_heading = heading;
                entry.last_vel = vel;
                entry.last_speed_mps = cur_speed;
                entry.last_dist_to_player = dist_to_player;
                entry.seen_ticks = 1;
                entry.last_seen_gen = gen;
                entry.reverts_in_window = 0;
                entry.max_speed_capped = false;
                return WarpVerdict::Normal;
            }

            entry.last_seen_gen = gen;

            if check_teleport
                && entry.seen_ticks >= MIN_SEEN_TICKS_FOR_WARP_CHECK
                && dt_s.is_some()
            {
                let dt = dt_s.unwrap_or(0.033);
                let jump_m = dist2d(entry.last_pos, pos);
                let ref_speed = max3_f32(entry.last_speed_mps, est_max_speed_mps, 65.0);
                let max_phys_m = ref_speed * dt + TELEPORT_PHYSICS_BUFFER_M;
                let threshold = if max_phys_m > MIN_TELEPORT_JUMP_M {
                    max_phys_m
                } else {
                    MIN_TELEPORT_JUMP_M
                };

                let moved_closer =
                    dist_to_player + CATCHUP_APPROACH_DELTA_M < entry.last_dist_to_player;
                let warped_into_catchup_zone =
                    dist_to_player < CATCHUP_WARP_ZONE_M && entry.last_dist_to_player > 20.0;

                if jump_m > threshold && (moved_closer || warped_into_catchup_zone) {
                    // Check anti-fight window for mandatory scripted set-pieces.
                    if now_ms.wrapping_sub(entry.revert_window_start_ms) > WARP_LOOP_WINDOW_MS {
                        entry.revert_window_start_ms = now_ms;
                        entry.reverts_in_window = 0;
                    }
                    entry.reverts_in_window = entry.reverts_in_window.saturating_add(1);

                    let should_log = match entry.last_log_ms {
                        None => true,
                        Some(prev) => now_ms.wrapping_sub(prev) >= LOG_COOLDOWN_MS,
                    };
                    if should_log {
                        entry.last_log_ms = Some(now_ms);
                    }

                    if entry.reverts_in_window > MAX_REVERTS_PER_WINDOW {
                        // Accept the scripted position to avoid fighting a mandatory mission warp.
                        entry.last_pos = pos;
                        entry.last_heading = heading;
                        entry.last_vel = vel;
                        entry.last_speed_mps = cur_speed;
                        entry.last_dist_to_player = dist_to_player;
                        entry.reverts_in_window = 0;
                        return WarpVerdict::YieldedToScript { jump_m, should_log };
                    }

                    // Keep baseline at last legitimate pose and instruct caller to revert.
                    return WarpVerdict::Revert {
                        pos: entry.last_pos,
                        heading: entry.last_heading,
                        vel: entry.last_vel,
                        jump_m,
                        should_log,
                    };
                }
            }

            entry.last_pos = pos;
            entry.last_heading = heading;
            entry.last_vel = vel;
            entry.last_speed_mps = cur_speed;
            entry.last_dist_to_player = dist_to_player;
            entry.seen_ticks = entry.seen_ticks.saturating_add(1);
            return WarpVerdict::Normal;
        }

        self.entries.push(TrackedVehicle {
            addr,
            model_hash,
            last_pos: pos,
            last_heading: heading,
            last_vel: vel,
            last_speed_mps: cur_speed,
            last_dist_to_player: dist_to_player,
            seen_ticks: 1,
            last_seen_gen: gen,
            revert_window_start_ms: now_ms,
            reverts_in_window: 0,
            last_log_ms: None,
            max_speed_capped: false,
        });
        WarpVerdict::Normal
    }

    /// Removes vehicles that were not seen on the current tick.
    pub fn prune_unseen(&mut self) {
        let gen = self.generation;
        self.entries.retain(|e| e.last_seen_gen == gen);
    }
}

/// 2D horizontal distance between two world points.
pub fn dist2d(a: Vec3, b: Vec3) -> f32 {
    hypot2d(a.x - b.x, a.y - b.y)
}

/// 2D Euclidean norm without `std` `f32::sqrt`.
pub fn hypot2d(dx: f32, dy: f32) -> f32 {
    sqrt_f32(dx * dx + dy * dy)
}

/// Fast, `#![no_std]` Newton-Raphson square root for non-negative `f32`.
pub fn sqrt_f32(x: f32) -> f32 {
    if !x.is_finite() || x <= 0.0 {
        return 0.0;
    }
    // Initial guess via IEEE-754 bit manipulation.
    let mut y = f32::from_bits((x.to_bits() >> 1) + 0x1fc0_0000);
    // 4 Newton-Raphson iterations give full f32 precision.
    for _ in 0..4 {
        y = 0.5 * (y + x / y);
    }
    y
}

fn max3_f32(a: f32, b: f32, c: f32) -> f32 {
    let ab = if a > b { a } else { b };
    if ab > c { ab } else { c }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqrt_and_hypot_accuracy() {
        assert!((sqrt_f32(0.0) - 0.0).abs() < 1e-6);
        assert!((sqrt_f32(9.0) - 3.0).abs() < 1e-5);
        assert!((sqrt_f32(2.0) - 1.4142135).abs() < 1e-5);
        assert!((hypot2d(3.0, 4.0) - 5.0).abs() < 1e-5);
        assert_eq!(sqrt_f32(-5.0), 0.0);
    }

    #[test]
    fn scope_classification_prioritizes_police_then_mission_then_pursuer() {
        assert_eq!(
            classify_vehicle(VehicleSignals {
                is_law: true,
                is_mission: true,
                driver_in_combat: true,
                power_percent: 50.0,
                dist_to_player_m: 40.0,
            }),
            VehicleScope::Police
        );
        assert_eq!(
            classify_vehicle(VehicleSignals {
                is_law: false,
                is_mission: true,
                driver_in_combat: false,
                power_percent: 0.0,
                dist_to_player_m: 80.0,
            }),
            VehicleScope::RaceMission
        );
        assert_eq!(
            classify_vehicle(VehicleSignals {
                is_law: false,
                is_mission: false,
                driver_in_combat: true,
                power_percent: 0.0,
                dist_to_player_m: 60.0,
            }),
            VehicleScope::OtherPursuer
        );
        assert_eq!(
            classify_vehicle(VehicleSignals {
                is_law: false,
                is_mission: false,
                driver_in_combat: false,
                power_percent: 25.0,
                dist_to_player_m: 120.0,
            }),
            VehicleScope::OtherPursuer
        );
        // Normal ambient traffic must never be touched.
        assert_eq!(
            classify_vehicle(VehicleSignals {
                is_law: false,
                is_mission: false,
                driver_in_combat: false,
                power_percent: 0.0,
                dist_to_player_m: 30.0,
            }),
            VehicleScope::Ambient
        );
    }

    #[test]
    fn scope_toggles_gate_each_category_independently() {
        let mut cfg = Config::default();
        assert!(scope_enabled(&cfg, VehicleScope::Police));
        assert!(scope_enabled(&cfg, VehicleScope::RaceMission));
        assert!(scope_enabled(&cfg, VehicleScope::OtherPursuer));
        assert!(!scope_enabled(&cfg, VehicleScope::Ambient));

        cfg.scope_police = false;
        assert!(!scope_enabled(&cfg, VehicleScope::Police));
        assert!(scope_enabled(&cfg, VehicleScope::RaceMission));

        cfg.scope_races_missions = false;
        cfg.scope_other_pursuers = false;
        assert!(!cfg.is_effectively_active());
    }

    #[test]
    fn speed_neutralize_resets_positive_boost_but_ignores_damage_slowdown() {
        let boosted = evaluate_speed_neutralize(40.0, 45.0, Vec3::new(40.0, 0.0, 0.0));
        assert!(boosted.reset_power_percent);
        assert!(boosted.reset_cheat_power);
        assert!(boosted.detected_boost);
        assert!(boosted.clamp_velocity.is_none());

        let damaged = evaluate_speed_neutralize(-30.0, 45.0, Vec3::new(20.0, 0.0, 0.0));
        assert!(!damaged.reset_power_percent);
        assert!(damaged.reset_cheat_power);
        assert!(!damaged.detected_boost);
    }

    #[test]
    fn speed_neutralize_clamps_rubberband_surge_preserving_z_velocity() {
        // Est max speed = 40 m/s -> surge limit = 44.8 m/s, cap = 42.0 m/s.
        let plan = evaluate_speed_neutralize(0.0, 40.0, Vec3::new(60.0, 0.0, -3.5));
        assert!(plan.detected_boost);
        let clamped = plan.clamp_velocity.expect("expected velocity clamp");
        assert!((clamped.x - 42.0).abs() < 0.05);
        assert!((clamped.y - 0.0).abs() < 0.05);
        assert!((clamped.z - (-3.5)).abs() < 1e-5);
        assert!((plan.apply_max_speed_cap.unwrap() - 42.0).abs() < 0.05);
    }

    #[test]
    fn speed_neutralize_allows_normal_downhill_margin() {
        // 43 m/s on a 40 m/s car is within the 12% margin (44.8 m/s).
        let plan = evaluate_speed_neutralize(0.0, 40.0, Vec3::new(43.0, 0.0, 0.0));
        assert!(!plan.detected_boost);
        assert!(plan.clamp_velocity.is_none());
    }

    #[test]
    fn initial_spawn_is_never_blocked_as_teleport() {
        let mut tracker = TeleportTracker::new();
        let player = Vec3::new(0.0, 0.0, 0.0);
        assert!(tracker.begin_tick(1000, player, false).is_none());
        let dt = tracker.begin_tick(1033, player, false);
        assert!(dt.is_some());

        // First two ticks of a newly spawned vehicle establish baseline.
        let v1 = tracker.update_vehicle(
            0x1000,
            0xABCD,
            Vec3::new(150.0, 0.0, 0.0),
            0.0,
            Vec3::new(-20.0, 0.0, 0.0),
            45.0,
            150.0,
            dt,
            1033,
            true,
        );
        assert_eq!(v1, WarpVerdict::Normal);

        // Even a huge move on tick 2 (streaming snap) is accepted before MIN_SEEN_TICKS.
        let dt2 = tracker.begin_tick(1066, player, false);
        let v2 = tracker.update_vehicle(
            0x1000,
            0xABCD,
            Vec3::new(40.0, 0.0, 0.0),
            0.0,
            Vec3::new(-20.0, 0.0, 0.0),
            45.0,
            40.0,
            dt2,
            1066,
            true,
        );
        assert_eq!(v2, WarpVerdict::Normal);
    }

    #[test]
    fn mid_chase_catchup_teleport_toward_player_is_reverted() {
        let mut tracker = TeleportTracker::new();
        let player = Vec3::new(0.0, 0.0, 0.0);
        tracker.begin_tick(1000, player, false);

        // Establish 3 normal ticks at ~180m behind player.
        for i in 1..=3 {
            let t = 1000 + i * 33;
            let dt = tracker.begin_tick(t, player, false);
            let pos = Vec3::new(180.0 - (i as f32), 0.0, 0.0);
            let v = tracker.update_vehicle(
                0x2000,
                0x1111,
                pos,
                1.5,
                Vec3::new(-30.0, 0.0, 0.0),
                45.0,
                pos.x,
                dt,
                t,
                true,
            );
            assert_eq!(v, WarpVerdict::Normal);
        }

        // Tick 4: AI police cruiser teleports 130m forward right behind player!
        let dt = tracker.begin_tick(1132, player, false);
        let verdict = tracker.update_vehicle(
            0x2000,
            0x1111,
            Vec3::new(45.0, 0.0, 0.0),
            1.5,
            Vec3::new(-30.0, 0.0, 0.0),
            45.0,
            45.0,
            dt,
            1132,
            true,
        );
        match verdict {
            WarpVerdict::Revert {
                pos,
                jump_m,
                should_log,
                ..
            } => {
                assert!((pos.x - 177.0).abs() < 1e-3);
                assert!(jump_m > 120.0);
                assert!(should_log);
            }
            other => panic!("expected Revert, got {other:?}"),
        }
    }

    #[test]
    fn cutscene_and_player_teleport_reset_baselines_safely() {
        let mut tracker = TeleportTracker::new();
        let player = Vec3::new(0.0, 0.0, 0.0);
        tracker.begin_tick(1000, player, false);
        let dt = tracker.begin_tick(1033, player, false);
        tracker.update_vehicle(
            0x3000,
            0x2222,
            Vec3::new(100.0, 0.0, 0.0),
            0.0,
            Vec3::ZERO,
            40.0,
            100.0,
            dt,
            1033,
            true,
        );
        assert_eq!(tracker.len(), 1);

        // Cutscene clears all tracked baselines.
        assert!(tracker.begin_tick(1066, player, true).is_none());
        assert_eq!(tracker.len(), 0);

        // Re-seed then simulate player fast-travel jump (>35m).
        tracker.begin_tick(2000, player, false);
        let dt2 = tracker.begin_tick(2033, player, false);
        tracker.update_vehicle(
            0x3000,
            0x2222,
            Vec3::new(100.0, 0.0, 0.0),
            0.0,
            Vec3::ZERO,
            40.0,
            100.0,
            dt2,
            2033,
            true,
        );
        assert_eq!(tracker.len(), 1);
        assert!(tracker
            .begin_tick(2066, Vec3::new(500.0, 0.0, 0.0), false)
            .is_none());
        assert_eq!(tracker.len(), 0);
    }

    #[test]
    fn repeated_forced_script_warp_yields_after_window_limit() {
        let mut tracker = TeleportTracker::new();
        let player = Vec3::new(0.0, 0.0, 0.0);
        tracker.begin_tick(1000, player, false);

        for i in 1..=3 {
            let t = 1000 + i * 33;
            let dt = tracker.begin_tick(t, player, false);
            tracker.update_vehicle(
                0x4000,
                0x3333,
                Vec3::new(200.0, 0.0, 0.0),
                0.0,
                Vec3::ZERO,
                40.0,
                200.0,
                dt,
                t,
                true,
            );
        }

        // First 5 forced warps are reverted; 6th within 2s yields to the script set-piece.
        for attempt in 1..=6 {
            let t = 1100 + attempt * 33;
            let dt = tracker.begin_tick(t, player, false);
            let verdict = tracker.update_vehicle(
                0x4000,
                0x3333,
                Vec3::new(30.0, 0.0, 0.0),
                0.0,
                Vec3::ZERO,
                40.0,
                30.0,
                dt,
                t,
                true,
            );
            if attempt <= MAX_REVERTS_PER_WINDOW {
                assert!(matches!(verdict, WarpVerdict::Revert { .. }));
            } else {
                assert!(matches!(verdict, WarpVerdict::YieldedToScript { .. }));
            }
        }
    }

    #[test]
    fn stats_summary_line_formats_cleanly() {
        let stats = ModStats {
            boosts_blocked: 7,
            global_race_clears: 2,
            stuck_warps_removed: 3,
            teleports_blocked: 4,
            tracked_vehicles: 12,
            active_in_scope: 5,
        };
        assert_eq!(stats.summary_line(), "Boosts: 9 | Warps: 7 | AI: 5");
    }
}
