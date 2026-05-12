# Plan 03: Mock MQTT Server

## Tasks
- [x] Create `mockserv_mqtt/` crate inside `mini_c3/`
- [x] `Cargo.toml` with `rumqttd` 0.20 dependency
- [x] `.cargo/config.toml` override to build for host target (not riscv32imc)
- [x] MQTT v5 broker listening on `0.0.0.0:1883`
- [x] Wildcard subscription `#` to receive all published messages
- [x] Print `[topic] payload` for each received publish
- [x] Print disconnect events with reason code
- [x] `cargo check` passes
- [x] `cargo clippy` passes
- [x] Fix `RouterConfig` — must set `max_connections` > 0 (default was 0 causing router thread panic)
- [x] Verified broker starts and subscribes successfully

## Bug Fix: StaticCell Panic on MQTT Reconnect
- [x] Replace `mk_static!` for TCP buffers in `connect()` with `Box::leak(Box::new(...))`
- [x] Root cause: `mk_static!` uses `StaticCell::uninit()` which panics on 2nd call — fatal in reconnect loop
- [x] `alloc_tcp_buf()` helper allocates from heap, safe for unlimited reconnects
- [x] `cargo check` + `cargo clippy` pass

## Bug Fix: MQTT Session Disconnect with No Recovery
- [x] Add `is_connected()` and `ensure_connected()` to `MqttClient`
- [x] Main loop calls `ensure_connected()` before each publish — auto-reconnects on drop
- [x] Suppress `DeviceAck(SubAck)` noise in mock server output
- [x] `MQTT_HOST` set to correct host LAN IP `192.168.1.122`

## Usage
```bash
cd mini_c3/mockserv_mqtt
cargo run
```
Then flash ESP32 with `MQTT_HOST` set to the broker machine's IP.

## Architecture
- `rumqttd::Broker` with v5 config
- Local link (`link_tx`/`link_rx`) for programmatic subscription
- Broker started on background thread
- Main thread receives `Notification::Forward` and prints payloads
