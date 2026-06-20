# Plan 08: Device Stuck After ~7 Hours — Root Cause Analysis

## Symptom

Device runs for ~7–8 hours then gets stuck (no MQTT publishes, no UART output).

## Evidence

- Plan 07 (`07_mqtt_reconnect_fix.md`) claims all tasks completed (`[x]`), but code review shows the fix is incomplete.
- 7–8h timing matches standard DHCP lease expiry (8h on most routers).

## Root Cause: Keepalive Starvation Still Present

### The Bug (main.rs:83-89)

```rust
// Current code — STILL BROKEN
while embassy_time::Instant::now() < deadline {
    let remaining = deadline - embassy_time::Instant::now();
    embassy_time::Timer::after(remaining.min(Duration::from_secs(30))).await;
    let _ = mqtt.drive().await;  // ← drive() AFTER the sleep, not DURING it
}
```

`drive()` only runs once per 30s tick. Between ticks, no MQTT keepalives (PINGREQ) are sent.
The broker drops the connection after its keepalive timeout (60s by default, matching `KEEPALIVE_SECS = 60`).

### Failure Chain

```
Boot → DHCP lease starts (8h)
...
~6h → Broker drops connection (keepalive starvation, PINGREQ only sent every 30s)
...
~7h → First publish after disconnect → ensure_connected() tries to reconnect
      → Reconnect fails silently (driver state / protocol error)
      → Device is now "stuck" — no MQTT publishes, no data flows
```

## Additional Issues

### 1. `read_sensor()` Hammers `drive()` Every 1ms (main.rs:155)

```rust
while embassy_time::Instant::now() < deadline {
    let _ = mqtt.drive().await;  // Called every 1ms during sensor wait
    let n = uart.read_buffered(&mut rx_buf[idx..]).unwrap_or(0);
    ...
}
```

This overwhelms the MQTT session with drive calls while the sensor loop blocks for up to 1 second.

### 2. `ensure_connected()` Uses Stale `is_connected()`

`is_connected()` only becomes accurate after `drive()` runs. So `ensure_connected()` may return early
thinking we're connected when we're actually not.

### 3. `drive()` Silently Swallows Errors (mqtt.rs:196)

```rust
let _ = self.session.drive().await;  // All drive failures silently ignored
```

## Plan 07 Claims vs Reality

| Claim | Reality |
|-------|---------|
| `[x] 2. Replace busy-wait with Timer+drive` | Still calls drive only once per 30s — keepalives still starved |
| `[x] 3. Move ensure_connected() inside retry loop` | Done in `publish()` but NOT in `read_sensor()` which also needs it |
| `[x] 4. cargo check && cargo clippy` | Cannot verify — terminal unresponsive |

## Issues Summary

| Issue | Severity | Status |
|-------|----------|--------|
| Keepalive starvation (drive only every 30s) | 🔴 Critical | Plan 07 claims fixed but code still broken |
| `read_sensor()` hammers `drive()` every 1ms | 🟡 High | Not addressed |
| `ensure_connected()` uses stale `is_connected()` | 🟡 High | Partially fixed in `publish()` only |
| `drive()` silently swallows errors | 🟢 Medium | Still present |
| DHCP lease expiry (known esp-radio issue) | 🟢 Info | Out of firmware control |

## Required Fix

### Fix 1: Drive MQTT During Wait, Not After (main.rs)

```rust
// Current (broken):
while embassy_time::Instant::now() < deadline {
    embassy_time::Timer::after(remaining.min(Duration::from_secs(30))).await;
    let _ = mqtt.drive().await;
}

// Should be:
loop {
    mqtt.drive().await;  // Send keepalives, process inbound
    let remaining = deadline - embassy_time::Instant::now();
    if remaining.is_zero() { break; }
    embassy_time::Timer::after(remaining.min(Duration::from_secs(30))).await;
}
```

### Fix 2: Stop Hammering `drive()` in `read_sensor()` (main.rs:155)

Only drive periodically (every ~100ms) instead of every 1ms polling iteration.

### Fix 3: Don't Silently Ignore `drive()` Errors (mqtt.rs:196)

Log or handle drive failures instead of `let _ = ...`.
