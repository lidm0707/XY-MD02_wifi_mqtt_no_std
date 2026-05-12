# Plan 00: WiFi Implementation for ESP32-C3

## Tasks
- [x] Add `esp-radio` (renamed from `esp-wifi`) + dependencies to `Cargo.toml`
- [x] Configure `.cargo/config.toml` with WiFi SSID/PASSWORD env vars
- [x] Create `src/wifi.rs` module for WiFi connection
- [x] Update `src/lib.rs` to expose wifi module
- [x] Update `src/bin/main.rs` to init WiFi then run Modbus loop
- [x] Add `esp-alloc` for heap (required by WiFi driver)
- [x] Add `esp-rtos` for WiFi scheduler
- [x] `cargo check` passes
- [x] `cargo clippy` passes

## Notes
- `esp-wifi` was renamed to `esp-radio` before esp-hal 1.0 shipped.
  No published `esp-wifi` version compiles with `esp-hal` 1.0/1.1.
  `esp-radio` 0.18 is the working crate.
- Credentials: `env!("SSID")` / `env!("PASSWORD")` from `.cargo/config.toml` `[env]` section.
  User copies `.env.sample` → `.env` and sets values in config.toml.
