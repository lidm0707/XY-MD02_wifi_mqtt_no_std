# Plan 07: MQTT Reconnect Reliability + Keepalive Fix

## Symptom
Device runs for ~7–8 hours then gets stuck (no MQTT publishes, no UART output).

## Root Cause Analysis (static analysis)

### What was ruled out
- **Memory leak in firmware code**: All allocations are `mk_static!` (BSS) or `heapless::Vec` (stack). 72 KB arena is never filled by firmware allocations alone.
- **Buffer aliasing UB**: minimq 0.11 drops the socket on disconnect (`handle_disconnect` → `self.connection = None`), releasing buffer borrows before recreation. The raw-pointer reborrow is *practically sound*.
- **Indefinite blocking in `connect()`**: 30s TCP timeout bounds it.

### Most likely trigger chain
```
Boot → DHCP assigns 8h lease → link stays up → no reconnects
...
~8h → DHCP renewal fails (known embassy-net/esp-radio issue) → IP lost
...
Broker drops connection (keepalive starvation, see below) → is_connected() = false
...
First reconnect fires → device gets stuck (driver state / protocol error / resource)
```

The 7–8h timing matches standard DHCP lease expiry (8h on most routers).

## Tasks

- [x] 0. Add reconnect counter + free-heap logging for observability.
- [x] 1. Add `assert!(!self.session.is_connected())` before socket recreation (catches invariant violation loudly).
- [ ] 2. Replace busy-wait poll loop with `Timer::after()` + periodic `drive()` (fixes keepalive starvation).
    - **Plan 08 analysis: fix was incomplete.** `drive()` still called once per 30s tick, NOT during the wait.
    - Keepalives still starved → broker drops connection after 60s.
    - See `08_stuck_7hours_analysis.md` for correct fix.
- [x] 3. Move `ensure_connected()` inside the publish retry loop (mid-loop disconnect doesn't hammer dead session).
- [ ] 4. `cargo check && cargo clippy` — cannot verify, terminal unresponsive.

## Architecture Changes

### Before: Busy-wait poll (keepalive starvation)
```rust
// main.rs:83-87
while embassy_time::Instant::now() < deadline {
    mqtt.poll().await;   // calls session.poll(), NOT drive()
}
```
`poll()` only waits for inbound progress. Keepalives (PINGREQ) are sent by `drive()`. Missing them → broker drops connection after 60s.

### After: Timer + periodic drive (INCOMPLETE — see Plan 08)
```rust
// main.rs:83-87
let deadline = embassy_time::Instant::now() + Duration::from_millis(SENSOR_POLL_MS);
while embassy_time::Instant::now() < deadline {
    let remaining = deadline - embassy_time::Instant::now();
    embassy_time::Timer::after(remaining.min(Duration::from_secs(30))).await;
    let _ = mqtt.drive().await;
}
```
`drive()` is called AFTER the sleep, not DURING it. Keepalives still starved between ticks.
See `08_stuck_7hours_analysis.md` for the correct fix.

### Before: `ensure_connected()` outside retry loop
```rust
// mqtt.rs:144-145
self.ensure_connected().await;  // only called once before loop
```
If connection drops mid-loop, retries hammer a dead session.

### After: `ensure_connected()` inside retry loop
```rust
// mqtt.rs:144-145
self.ensure_connected().await;  // called before each retry
```

### Before: Raw pointer + no invariant check
```rust
// mqtt.rs:106-107
let tcp_rx: &'static mut [u8; TCP_RX_BUF_SIZE] = unsafe { &mut *self.tcp_rx };
```
Relies on unverified invariant (minimq drops socket on disconnect). Silent corruption if invariant breaks.

### After: Checked invariant
```rust
// mqtt.rs:106-107
assert!(!self.session.is_connected(), "socket not dropped by minimq");
let tcp_rx: &'static mut [u8; TCP_RX_BUF_SIZE] = unsafe { &mut *self.tcp_rx };
```
Fails loudly if minimq changes behavior.

## Logging Added
- Reconnect counter (printed once per `connect()` call).
- Free heap printed every 60 seconds (to detect leaks from esp-radio internals).

## Files Changed
- `src/mqtt.rs` — reconnect invariant + logging
- `src/bin/main.rs` — busy-wait → Timer+drive + logging
