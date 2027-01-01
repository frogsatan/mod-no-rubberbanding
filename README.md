# No Rubberbanding & Catchup (`viper_no_rubberbanding.dll`)

Stops GTA VI's artificial AI vehicle rubberbanding, catchup speed boosts, and mid-chase or mid-race catchup teleports across police chases, races, missions, and other AI pursuers — without ever nerfing the player's own vehicle or touching normal ambient traffic.

## Features
- **Disable Catchup Speed Boost (Rubberbanding)**:
  - Clears GTA VI's global race rubberbanding system (`VEHICLE::_RACE_CLEAR_GLOBAL_RUBBER_BANDING`) whenever activated.
  - Resets AI persistent top-speed catchup boosts (`MODIFY_VEHICLE_TOP_SPEED` -> `0%`) and per-frame engine torque multipliers (`SET_VEHICLE_CHEAT_POWER_INCREASE` -> `1.0`).
  - Caps AI vehicles that surge past their stock handling top speed (`GET_VEHICLE_ESTIMATED_MAX_SPEED`, with a 12% margin for downhill momentum and slipstreaming).
- **Disable Catchup Teleports**:
  - Removes script-registered stuck-check warps (`REMOVE_VEHICLE_STUCK_CHECK`) from in-scope AI vehicles.
  - Tracks active AI vehicles and reverts sudden discontinuous catchup jumps toward/ahead of the player back to their last legitimate position, heading, and velocity.
  - Safe guards: never blocks initial spawns, cutscenes, pause/loading transitions, fast travel, or the player's own vehicle, and automatically yields to repeated mandatory scripted mission set-pieces.
- **Independent Scope Toggles** (all default ON):
  - **Police Chases** (`_IS_LAW_ENFORCEMENT_VEHICLE`)
  - **Races & Missions** (`IS_ENTITY_A_MISSION_ENTITY` + global race rubberbanding)
  - **Other AI Pursuers** (AI drivers in combat with the player or using cheat-power boosts)
- **Live Telemetry**:
  - Live counters (`Boosts | Warps | AI`) shown directly in the in-game Mod Menu status row and logged cleanly to `viper_no_rubberbanding.log`.
- **Full Configuration**:
  - Standardized VIper Mod Menu (auto-assigned in **Key Bindings**), optional rebindable `toggle` hotkey, persistent TOML settings, and custom dark-theme Launcher HTML UI (`viper_no_rubberbanding.ui.html`).


## Building
```sh
cargo test --target $(rustc -vV | sed -n 's/^host: //p')
cargo build --release --locked
```
