# Plan 04: Modbus RX Reliability + MQTT Keepalive Fix

## Tasks
- [x] Fix RX FIFO drain — inter-byte gap at 9600 baud caused `read_ready()` to exit prematurely, leaving stale bytes
- [x] Replace blocking `delay.delay_millis(1)` with async `embassy_time::Timer` in Modbus read loop
- [x] Drive `mqtt.drive()` during Modbus response wait to keep MQTT session alive
- [x] Add Modbus inter-frame delay (4ms) after TX before reading response
- [x] Use `read_buffered()` instead of `read()` for non-blocking UART reads
- [x] Add CRC validation via rmodbus `parse_u16()` — rejects corrupted frames
- [x] Add retry loop (3 attempts) with re-drain between retries
- [x] Fix TCP buffer leak — `Box::leak` on every reconnect exhausted 72KB heap; replaced with `mk_static!` + raw pointer reuse
- [x] `cargo check` passes
- [x] `cargo clippy` passes
- [x] `cargo build --release` passes

## Root Causes

### Modbus data corruption (progressive degradation)
The drain loop `while uart.read_ready() { read(1 byte) }` after TX exits prematurely
when the RX FIFO is momentarily empty between bytes at 9600 baud (~1ms inter-byte gap).
Stale bytes from previous incomplete responses accumulate and corrupt subsequent reads.

**Fix**: `drain_rx()` iterates 5× with 2ms async delays between drain passes (10ms total),
catching all in-flight stale bytes. Also drains both before TX and after the inter-frame delay.

### MQTT disconnect / duplicate client_id
Blocking `delay.delay_millis(1)` in the Modbus read loop starved the embassy executor,
preventing MQTT keepalive (PINGREQ) from being sent within the 60s window.

**Fix**: All delays are now async (`embassy_time::Timer`). `mqtt.drive()` is called inside
the Modbus read loop, ensuring the session is polled even during response waits.

### TCP buffer heap exhaustion
`Box::leak(Box::new([0u8; 1024]))` on every reconnect leaked 2KB per reconnect.
After ~30 reconnects, the 72KB heap would be exhausted.

**Fix**: TCP buffers allocated once via `mk_static!` in `MqttClient::new()`, stored as
raw pointers, and safely re-borrowed on each `connect()` call (previous socket is dropped
by minimq Session on disconnect, releasing the borrow).

## Architecture
- `read_sensor()` — async function with retry loop: drain → TX → inter-frame delay → drain → read with MQTT drive → CRC validate
- `drain_rx()` — async function: 5 iterations of read-all-available + 2ms delay
- Frame parsing uses dynamic length: slave_id(1) + func(1) + byte_count(1) + data(byte_count) + CRC(2)
- `parse_u16()` from rmodbus validates CRC, slave ID, and function code
