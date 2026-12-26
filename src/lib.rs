//! No Rubberbanding & Catchup (`viper_no_rubberbanding.dll`)
//!
//! Stops GTA VI AI vehicle rubberbanding, artificial catchup speed/cheat-power
//! boosts, and mid-chase or mid-race catchup teleports across police chases,
//! races, missions, and other AI pursuers.

#![cfg_attr(not(test), no_std)]
#![cfg_attr(test, allow(dead_code))]

extern crate alloc;

pub mod config;
pub mod logic;
pub mod natives;

use alloc::format;
use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::commands;
use viper::menu::{Event, Menu, MenuHandler, Page, Row};
use viper::{Flow, Game, Mod, Result, ScriptHandle};

use crate::config::Config;
use crate::logic::{
    classify_vehicle, dist2d, evaluate_speed_neutralize, scope_enabled, ModStats,
    TeleportTracker, VehicleSignals, WarpVerdict,
};

#[cfg(not(test))]
viper::register!(register);

/// Fast tick interval (~30 Hz) so per-frame cheat-power boosts and sudden
/// catchup teleports are caught immediately with minimal idle overhead.
const TICK_MS: u64 = 33;

/// Maximum distance (meters) from the player to scan AI vehicles.
const SCAN_RADIUS_M: f32 = 450.0;

// Menu page IDs.
const PAGE_MAIN: u32 = 1;

// Row indices on PAGE_MAIN.
const ROW_STATUS: usize = 0;
const ROW_ENABLED: usize = 1;
const ROW_SPEED_BOOST: usize = 2;
const ROW_TELEPORTS: usize = 3;
const ROW_SCOPE_POLICE: usize = 4;
const ROW_SCOPE_RACES: usize = 5;
const ROW_SCOPE_OTHER: usize = 6;
const ROW_DEBUG_LOG: usize = 7;
const ROW_RESET_STATS: usize = 8;

struct ModState {
    cfg: Config,
    tracker: TeleportTracker,
    stats: ModStats,
}

impl ModState {
    fn new() -> Self {
        Self {
            cfg: Config::default(),
            tracker: TeleportTracker::new(),
            stats: ModStats::default(),
        }
    }
}

fn register(m: &mut Mod) {
    let state = Rc::new(RefCell::new(ModState::new()));

    // Standardized Mod Menu button (auto-assigned in VIper Launcher Key Bindings).
    m.mod_menu(NoRubberbandMenu {
        state: Rc::clone(&state),
    });

    // Rebindable quick toggle (unbound by default per VIper keybinding rules).
    let toggle_state = Rc::clone(&state);
    m.unbound_action("toggle", move |g| {
        let on = {
            let mut st = toggle_state.borrow_mut();
            st.cfg.enabled = !st.cfg.enabled;
            let _ = st.cfg.save(g);
            if !st.cfg.enabled {
                release_all_speed_caps(g, &mut st.tracker);
                st.tracker.reset_baselines();
            }
            st.cfg.enabled
        };
        if on {
            viper::log!("No Rubberbanding & Catchup enabled");
            g.notify("No Rubberbanding & Catchup: ON")
        } else {
            viper::log!("No Rubberbanding & Catchup disabled");
            g.notify("No Rubberbanding & Catchup: OFF")
        }
    });

    // Load saved settings and start the periodic enforcement loop once in-world.
    let start_state = Rc::clone(&state);
    m.on_start(move |g| {
        {
            let mut st = start_state.borrow_mut();
            st.cfg = Config::load(g);
            viper::log!(
                "No Rubberbanding & Catchup v0.1.0-beta.1 loaded (enabled={}, speed_boost={}, teleports={}, police={}, races={}, other={})",
                st.cfg.enabled,
                st.cfg.disable_speed_boost,
                st.cfg.disable_teleports,
                st.cfg.scope_police,
                st.cfg.scope_races_missions,
                st.cfg.scope_other_pursuers
            );
        }

        let tick_state = Rc::clone(&start_state);
        g.every(TICK_MS, move |g| {
            tick(g, &mut tick_state.borrow_mut());
            Ok(Flow::Continue)
        });
        Ok(())
    });

    // Cleanly restore any modified vehicle max-speed caps on hot reload / unload.
    let unload_state = Rc::clone(&state);
    m.on_unload(move |g| {
        let mut st = unload_state.borrow_mut();
        release_all_speed_caps(g, &mut st.tracker);
        st.tracker.reset_baselines();
        viper::log!(
            "No Rubberbanding & Catchup unloaded (boosts_blocked={}, race_clears={}, stuck_warps_removed={}, teleports_blocked={})",
            st.stats.boosts_blocked,
            st.stats.global_race_clears,
            st.stats.stuck_warps_removed,
            st.stats.teleports_blocked
        );
        Ok(())
    });
}

/// Releases `SET_VEHICLE_MAX_SPEED` (`0.0`) on every vehicle we capped.
fn release_all_speed_caps(g: &Game<'_>, tracker: &mut TeleportTracker) {
    let capped = tracker.capped_vehicle_addrs();
    if capped.is_empty() {
        return;
    }
    for veh in g.vehicles() {
        let addr = veh.address();
        if capped.contains(&addr) {
            if let Ok(handle) = veh.handle() {
                let _ = natives::set_vehicle_max_speed(g, handle, 0.0);
            }
            tracker.mark_max_speed_capped(addr, false);
        }
    }
}

/// Core 30 Hz enforcement tick.
fn tick(g: &Game<'_>, st: &mut ModState) {
    if !st.cfg.is_effectively_active() {
        st.stats.active_in_scope = 0;
        st.stats.tracked_vehicles = 0;
        return;
    }

    let player = match g.player() {
        Ok(p) => p,
        Err(_) => return,
    };
    let player_pos = match player.position() {
        Ok(p) => p,
        Err(_) => return,
    };
    let player_addr = player.address();
    let player_handle = player.handle().unwrap_or(ScriptHandle::NONE);
    let player_veh_addr = player.vehicle().ok().flatten().map(|v| v.address());

    let cutscene = g.cutscene_active();
    let now_ms = commands::game_timer(g);
    let dt_s = st.tracker.begin_tick(now_ms, player_pos, cutscene);

    // Never interfere during cutscenes.
    if cutscene {
        st.stats.active_in_scope = 0;
        return;
    }

    // 1. Neutralize GTA VI's global race rubberbanding subsystem when Races/Missions is enabled.
    if st.cfg.disable_speed_boost
        && st.cfg.scope_races_missions
        && natives::is_global_race_rubber_banding_active()
    {
        if natives::clear_global_race_rubber_banding(g) {
            st.stats.global_race_clears = st.stats.global_race_clears.saturating_add(1);
            if st.cfg.debug_log {
                viper::log!(
                    "Cleared global race rubberbanding (total clears: {})",
                    st.stats.global_race_clears
                );
            }
        }
    }

    let mut active_in_scope: usize = 0;

    // 2. Scan active AI vehicles in the world pool.
    for veh in g.vehicles() {
        let addr = veh.address();
        // NEVER touch the player's own vehicle.
        if Some(addr) == player_veh_addr {
            continue;
        }
        if !veh.is_alive() {
            continue;
        }

        let pos = match veh.position() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let dist = dist2d(pos, player_pos);
        if dist > SCAN_RADIUS_M {
            continue;
        }

        // Only evaluate vehicles driven by an AI ped (never parked empty cars or player).
        let driver = match veh.driver() {
            Ok(Some(d)) => d,
            _ => continue,
        };
        if driver.address() == player_addr || !driver.is_alive() {
            continue;
        }

        let veh_handle = match veh.handle() {
            Ok(h) if h != ScriptHandle::NONE => h,
            _ => continue,
        };

        let is_law = natives::is_law_enforcement_vehicle(g, veh_handle);
        let is_mission = natives::is_mission_entity(g, veh_handle);
        let driver_in_combat = if !is_law && !is_mission && player_handle != ScriptHandle::NONE {
            driver
                .handle()
                .ok()
                .filter(|h| *h != ScriptHandle::NONE)
                .map(|dh| natives::is_ped_in_combat(g, dh, player_handle))
                .unwrap_or(false)
        } else {
            false
        };
        let power_pct = veh.power_percent().unwrap_or(0.0);

        let scope = classify_vehicle(VehicleSignals {
            is_law,
            is_mission,
            driver_in_combat,
            power_percent: power_pct,
            dist_to_player_m: dist,
        });

        if !scope_enabled(&st.cfg, scope) {
            continue;
        }

        active_in_scope = active_in_scope.saturating_add(1);

        let vel = veh.velocity().unwrap_or_default();
        let heading = veh.heading().unwrap_or(0.0);
        let model_hash = veh.model().map(|m| m.hash()).unwrap_or(0);
        let est_max_speed = natives::vehicle_estimated_max_speed(g, veh_handle);

        // 2a. Disable Catchup Teleports: strip stuck-check warps + detect sudden catchup jumps.
        if st.cfg.disable_teleports {
            if natives::has_stuck_vehicle_check(g, veh_handle)
                && natives::remove_vehicle_stuck_check(g, veh_handle)
            {
                st.stats.stuck_warps_removed = st.stats.stuck_warps_removed.saturating_add(1);
                if st.cfg.debug_log {
                    viper::log!(
                        "Removed stuck-check warp from {:?} vehicle 0x{:X} (model 0x{:08X}, dist {:.0}m)",
                        scope,
                        addr,
                        model_hash,
                        dist
                    );
                }
            }

            let verdict = st.tracker.update_vehicle(
                addr,
                model_hash,
                pos,
                heading,
                vel,
                est_max_speed,
                dist,
                dt_s,
                now_ms,
                true,
            );

            match verdict {
                WarpVerdict::Normal => {}
                WarpVerdict::Revert {
                    pos: prev_pos,
                    heading: prev_heading,
                    vel: prev_vel,
                    jump_m,
                    should_log,
                } => {
                    let _ = veh.set_position(prev_pos);
                    let _ = veh.set_heading(prev_heading);
                    let _ = veh.set_velocity(prev_vel);
                    st.stats.teleports_blocked = st.stats.teleports_blocked.saturating_add(1);
                    if st.cfg.debug_log && should_log {
                        viper::log!(
                            "Blocked {:?} catchup teleport ({:.1}m jump -> reverted, total warps blocked: {})",
                            scope,
                            jump_m,
                            st.stats.teleports_blocked
                        );
                    }
                    // Skip speed neutralization on the exact tick we reverted position.
                    continue;
                }
                WarpVerdict::YieldedToScript { jump_m, should_log } => {
                    if st.cfg.debug_log && should_log {
                        viper::log!(
                            "Yielded to repeated scripted warp ({:.1}m) on {:?} vehicle 0x{:X}",
                            jump_m,
                            scope,
                            addr
                        );
                    }
                }
            }
        } else {
            // Still record tracked vehicle so max-speed cap cleanup tracks it.
            let _ = st.tracker.update_vehicle(
                addr,
                model_hash,
                pos,
                heading,
                vel,
                est_max_speed,
                dist,
                dt_s,
                now_ms,
                false,
            );
        }

        // 2b. Disable Catchup Speed Boost (Rubberbanding).
        if st.cfg.disable_speed_boost {
            let plan = evaluate_speed_neutralize(power_pct, est_max_speed, vel);

            if plan.reset_power_percent {
                let _ = veh.set_power_percent(0.0);
            }
            if plan.reset_cheat_power {
                let _ = natives::set_vehicle_cheat_power(g, veh_handle, 1.0);
            }
            if let Some(cap) = plan.apply_max_speed_cap {
                if natives::set_vehicle_max_speed(g, veh_handle, cap) {
                    st.tracker.mark_max_speed_capped(addr, true);
                }
            }
            if let Some(clamped_vel) = plan.clamp_velocity {
                let _ = veh.set_velocity(clamped_vel);
            }
            if plan.detected_boost {
                st.stats.boosts_blocked = st.stats.boosts_blocked.saturating_add(1);
                if st.cfg.debug_log {
                    viper::log!(
                        "Neutralized {:?} catchup speed boost (power_pct={:.1}%, est_max={:.1}m/s, total boosts: {})",
                        scope,
                        power_pct,
                        est_max_speed,
                        st.stats.boosts_blocked
                    );
                }
            }
        }
    }

    st.tracker.prune_unseen();
    st.stats.active_in_scope = active_in_scope;
    st.stats.tracked_vehicles = st.tracker.len();
}

// ---------------------------------------------------------------------------
// In-Game Overlay Menu
// ---------------------------------------------------------------------------

struct NoRubberbandMenu {
    state: Rc<RefCell<ModState>>,
}

impl NoRubberbandMenu {
    fn build_rows(&self) -> Vec<Row> {
        let st = self.state.borrow();
        let status = st.stats.summary_line();
        vec![
            Row::action(status)
                .description("Live session telemetry (select to show notification)."),
            Row::toggle("Mod Enabled", st.cfg.enabled)
                .description("Master switch for No Rubberbanding & Catchup."),
            Row::toggle("Disable Catchup Speed Boost", st.cfg.disable_speed_boost)
                .description("Neutralizes AI rubberbanding, cheat-power boosts, and top-speed surges."),
            Row::toggle("Disable Catchup Teleports", st.cfg.disable_teleports)
                .description("Blocks AI stuck-check warps and sudden mid-chase/mid-race teleports."),
            Row::toggle("Scope: Police Chases", st.cfg.scope_police)
                .description("Apply to law enforcement vehicles pursuing the player."),
            Row::toggle("Scope: Races & Missions", st.cfg.scope_races_missions)
                .description("Apply to race opponents, mission vehicles, and global race rubberbanding."),
            Row::toggle("Scope: Other AI Pursuers", st.cfg.scope_other_pursuers)
                .description("Apply to hostile AI drivers in combat or using cheat boosts."),
            Row::toggle("Debug Logging", st.cfg.debug_log)
                .description("Log blocked boosts and catchup teleports to viper_no_rubberbanding.log."),
            Row::action("Reset Live Counters")
                .description("Zero the session telemetry counters."),
        ]
    }

    fn build_main_page(&self) -> Page {
        Page::new(PAGE_MAIN, "NO RUBBERBANDING", self.build_rows())
    }
}

impl MenuHandler for NoRubberbandMenu {
    fn open(&mut self, _g: &Game<'_>) -> Result<Page> {
        Ok(self.build_main_page())
    }

    fn event(&mut self, g: &Game<'_>, m: &mut Menu, e: Event) -> Result<()> {
        let Event::Selected { page: PAGE_MAIN, row } = e else {
            return Ok(());
        };

        match row {
            ROW_STATUS => {
                let line = self.state.borrow().stats.summary_line();
                g.notify(&format!("No Rubberbanding — {line}"))?;
            }
            ROW_ENABLED => {
                let mut st = self.state.borrow_mut();
                st.cfg.enabled = !st.cfg.enabled;
                let _ = st.cfg.save(g);
                if !st.cfg.enabled {
                    release_all_speed_caps(g, &mut st.tracker);
                    st.tracker.reset_baselines();
                }
            }
            ROW_SPEED_BOOST => {
                let mut st = self.state.borrow_mut();
                st.cfg.disable_speed_boost = !st.cfg.disable_speed_boost;
                let _ = st.cfg.save(g);
                if !st.cfg.disable_speed_boost {
                    release_all_speed_caps(g, &mut st.tracker);
                }
            }
            ROW_TELEPORTS => {
                let mut st = self.state.borrow_mut();
                st.cfg.disable_teleports = !st.cfg.disable_teleports;
                let _ = st.cfg.save(g);
                if !st.cfg.disable_teleports {
                    st.tracker.reset_baselines();
                }
            }
            ROW_SCOPE_POLICE => {
                let mut st = self.state.borrow_mut();
                st.cfg.scope_police = !st.cfg.scope_police;
                let _ = st.cfg.save(g);
            }
            ROW_SCOPE_RACES => {
                let mut st = self.state.borrow_mut();
                st.cfg.scope_races_missions = !st.cfg.scope_races_missions;
                let _ = st.cfg.save(g);
            }
            ROW_SCOPE_OTHER => {
                let mut st = self.state.borrow_mut();
                st.cfg.scope_other_pursuers = !st.cfg.scope_other_pursuers;
                let _ = st.cfg.save(g);
            }
            ROW_DEBUG_LOG => {
                let mut st = self.state.borrow_mut();
                st.cfg.debug_log = !st.cfg.debug_log;
                let _ = st.cfg.save(g);
            }
            ROW_RESET_STATS => {
                self.state.borrow_mut().stats.reset();
                g.notify("No Rubberbanding counters reset.")?;
            }
            _ => {}
        }

        if let Some(page) = m.page_mut() {
            page.set_rows(self.build_rows());
        }
        Ok(())
    }
}
