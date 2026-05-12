# Plan 02: MQTT Client Integration

## Tasks
- [x] Add MQTT env vars to `.cargo/config.toml` (MQTT_HOST, MQTT_PORT, MQTT_CLIENT_ID, MQTT_TOPIC)
- [x] Add `minimq` 0.11 dependency to `Cargo.toml`
- [x] Create `src/mqtt.rs` module with MqttClient using minimq + embassy-net TCP
- [x] Use `static_cell` for MQTT and TCP buffers (avoids self-referential lifetime issues)
- [x] Implement `connect()` with TCP reconnect loop
- [x] Implement `publish()` with QoS 0 (AtMostOnce)
- [x] Implement `poll()` for keepalive / inbound message handling
- [x] Update `src/lib.rs` to expose mqtt module
- [x] Update `src/bin/main.rs` to publish JSON sensor data after each Modbus read
- [x] JSON payload format: `{"temp":XX.X,"hum":YY.Y}`
- [x] Custom `write_f32` for no_std float formatting (no `fmt::Display` for f32)
- [x] `cargo check` passes
- [x] `cargo clippy` passes
- [x] Create `mini_c3_mqtt_test` crate with rumqttd broker for testing
- [x] Test broker listens on 0.0.0.0:1883, MQTT v5, wildcard subscription
- [x] Test broker `cargo check` + `cargo clippy` passes

## Architecture
- ESP32 → WiFi → DHCP → MQTT connect → loop: Modbus read → JSON publish → poll keepalive
- `MqttClient` owns `Session<'static, TcpSocket<'static>>` via static-cell buffers
- Each TCP connect allocates new static-cell buffers (safe for reconnect)
- `minimq` provides MQTT v5 client, `embassy-net` provides TCP transport
