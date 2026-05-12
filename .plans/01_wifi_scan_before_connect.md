# Plan 01: WiFi Scan Before Connect

## Problem
WiFi connection failed with `NoAccessPointFound` — the ESP32 tried to connect
without first verifying the AP is reachable.

## Tasks
- [x] Add `esp_radio::wifi::scan::ScanConfig` import
- [x] Add scan step in `connection_task` before `connect_async`
- [x] Print all discovered APs (SSID, channel, RSSI, auth method)
- [x] Skip connect if target SSID not found in scan results
- [x] Extract magic numbers to `const` values
- [x] `cargo check` passes
- [x] `cargo clippy` passes
