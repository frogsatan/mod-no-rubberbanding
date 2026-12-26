# Changelog

## v0.1.0-beta.1
- Initial beta release of **No Rubberbanding & Catchup** (`viper_no_rubberbanding.dll`).
- Neutralizes GTA VI's global race rubberbanding subsystem (`VEHICLE::_RACE_CLEAR_GLOBAL_RUBBER_BANDING`), per-vehicle AI top-speed catchup boosts (`MODIFY_VEHICLE_TOP_SPEED`), per-frame AI cheat-power torque multipliers (`SET_VEHICLE_CHEAT_POWER_INCREASE`), and AI speed surges above stock handling limits.
- Strips AI stuck-check warps (`VEHICLE::REMOVE_VEHICLE_STUCK_CHECK`) and detects/reverts sudden mid-chase or mid-race catchup teleports toward the player, with strict guards for initial spawns, cutscenes, pauses, fast travel, and the player's own vehicle.
- Independent toggles (all default ON) for **Catchup Speed Boosts**, **Catchup Teleports**, **Police Chases**, **Races & Missions**, **Other AI Pursuers**, and **Debug Logging** in the standardized in-game Mod Menu, TOML config, and custom Launcher HTML UI.
- Live telemetry counters in the menu status row and `viper_no_rubberbanding.log`.
