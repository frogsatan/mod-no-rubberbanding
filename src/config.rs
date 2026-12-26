//! Persistent configuration for No Rubberbanding & Catchup.
//!
//! All settings live under `[mod]` in `mods\viper_no_rubberbanding.toml` (and
//! `mods\viper_no_rubberbanding\settings.toml` when saved from the in-game menu),
//! kept in sync with `viper_no_rubberbanding.ui.html`.

use viper::{Game, Result};

/// Configurable runtime options. All protection toggles default to `true`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// Master switch for the mod.
    pub enabled: bool,
    /// Neutralize AI rubberbanding / cheat-power / top-speed catchup boosts.
    pub disable_speed_boost: bool,
    /// Block mid-chase / mid-race AI catchup teleports & stuck-check warps.
    pub disable_teleports: bool,
    /// Scope: law enforcement vehicles during police chases.
    pub scope_police: bool,
    /// Scope: race opponents and mission vehicles (plus global race rubberbanding).
    pub scope_races_missions: bool,
    /// Scope: other AI pursuers in combat with the player or using cheat boosts.
    pub scope_other_pursuers: bool,
    /// Emit concise event lines to `viper_no_rubberbanding.log` when boosts/warps are blocked.
    pub debug_log: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: true,
            disable_speed_boost: true,
            disable_teleports: true,
            scope_police: true,
            scope_races_missions: true,
            scope_other_pursuers: true,
            debug_log: true,
        }
    }
}

impl Config {
    /// Reads persisted settings from `Game::settings()`, falling back to defaults.
    pub fn load(g: &Game<'_>) -> Self {
        let s = g.settings();
        let d = Self::default();
        Self {
            enabled: s.get_bool("enabled").unwrap_or(d.enabled),
            disable_speed_boost: s
                .get_bool("disable_speed_boost")
                .unwrap_or(d.disable_speed_boost),
            disable_teleports: s
                .get_bool("disable_teleports")
                .unwrap_or(d.disable_teleports),
            scope_police: s.get_bool("scope_police").unwrap_or(d.scope_police),
            scope_races_missions: s
                .get_bool("scope_races_missions")
                .unwrap_or(d.scope_races_missions),
            scope_other_pursuers: s
                .get_bool("scope_other_pursuers")
                .unwrap_or(d.scope_other_pursuers),
            debug_log: s.get_bool("debug_log").unwrap_or(d.debug_log),
        }
    }

    /// Writes all fields back to `Game::settings()` and flushes to disk.
    pub fn save(&self, g: &Game<'_>) -> Result<()> {
        let s = g.settings();
        s.set("enabled", self.enabled)?;
        s.set("disable_speed_boost", self.disable_speed_boost)?;
        s.set("disable_teleports", self.disable_teleports)?;
        s.set("scope_police", self.scope_police)?;
        s.set("scope_races_missions", self.scope_races_missions)?;
        s.set("scope_other_pursuers", self.scope_other_pursuers)?;
        s.set("debug_log", self.debug_log)?;
        s.save()
    }

    /// Whether at least one protection mode AND at least one scope are active.
    pub const fn is_effectively_active(&self) -> bool {
        self.enabled
            && (self.disable_speed_boost || self.disable_teleports)
            && (self.scope_police || self.scope_races_missions || self.scope_other_pursuers)
    }
}
