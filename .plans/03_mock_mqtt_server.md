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

## Bug Fix: rumqttd 0.20 drops MQTT v5 connections after publish
- [x] Replaced `rumqttd` (embedded broker) with `mosquitto` (Docker) + `rumqttc` (subscriber)
- [x] `rumqttd` 0.20 has a bug where it resets TCP connection after receiving first MQTT v5 PUBLISH
- [x] `mosquitto` 2.1.2 in Docker is a production-grade broker with full MQTT v5 support
- [x] `rumqttc` subscriber connects to local mosquitto, subscribes to `#`, prints `[topic] payload`
- [x] `cargo check` + `cargo clippy` pass

## Usage
```bash
# Start mosquitto broker (Docker)
docker run --rm -d --name mosquitto -p 1883:1883 \
  -v /tmp/mosquitto/mosquitto.conf:/mosquitto/config/mosquitto.conf \
  eclipse-mosquitto:2

# Start mock subscriber
cd mini_c3/mockserv_mqtt
cargo run

# Flash ESP32 (other terminal)
cd mini_c3 && cargo run
```

## Bug Fix: ConnectionReset every 10 seconds (TCP timeout + blocking delay)
- [x] Removed `socket.set_timeout(10s)` — timeout caused `embassy_net` TcpSocket read to error when no data arrives during `minimq` `drive()`/`poll()`
- [x] Root cause: 10s TCP timeout + 2s blocking `delay.delay_millis()` + only one `drive()` call per loop = socket times out, minimq sees `ConnectionReset`, disconnects
- [x] Mosquitto logs confirmed: client connected OK, then "disconnected: connection closed by client" after exactly 10s (the TCP timeout)
- [x] Fix: set `socket.set_timeout(None)`, replace blocking delay with `embassy_time::Timer` + periodic `drive()` calls during the 2s wait period
- [x] Changed "published (no ack)" to "published (qos0)" — QoS 0 never expects an ack, `Ok(None)` is correct
- [x] `cargo check` + `cargo clippy` + `cargo test` pass

## Architecture
- `mosquitto` 2.1.2 in Docker as MQTT v5 broker
- `rumqttc::AsyncClient` subscriber connects to local mosquitto
- Wildcard subscription `#` to receive all published messages
- Prints `[topic] payload` for each received publish
