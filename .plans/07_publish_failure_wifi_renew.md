# Plan: Publish Failure → Renew WiFi / Reconnect MQTT

## Goal
When `mqtt.publish()` exhausts its retries, the network or broker is presumed
dead. Force a WiFi renew (scan + reconnect) and wait a backoff window before
the next attempt, so the device self-heals instead of looping on dead TCP.

## Root Cause
`connection_task` owns `WifiController` and blocks on
`wait_for_disconnect_async()`. Nothing outside that task can trigger a
reconnect, so a half-dead radio (associated but no route) never renews on
its own. MQTT `connect()` then spins on TCP failures forever.

## Design
- `src/wifi.rs`: add a static `Signal<CriticalSectionRawMutex, ()>` named
  `FORCE_RENEW`. `connection_task` `select`s between natural disconnect and
  the signal. On signal: `disconnect_async()`, loop back to scan/connect.
  Expose `pub fn request_renew()` that signals.
- `src/mqtt.rs`: after `PUBLISH_MAX_RETRIES` exhausted in `publish()`,
  call `crate::wifi::request_renew()` then sleep `PUBLISH_BACKOFF_SECS`.
  Next main-loop iteration naturally reconnects MQTT once WiFi is back.
- Add `embassy-sync = { version = "0.8", features = ["defmt"] }` to Cargo.toml
  (already transitive, declared for direct use).

## Tasks
- [x] 0. Add `embassy-sync` dep in `Cargo.toml`.
- [x] 1. `src/wifi.rs`: add `FORCE_RENEW` signal + `request_renew()` + `select`
      in `connection_task`. Clear stale signal before wait.
- [x] 2. `src/mqtt.rs`: add `PUBLISH_BACKOFF_SECS` const; on retry exhaustion
      call `crate::wifi::request_renew()` + backoff sleep.
- [x] 3. `cargo check && cargo clippy` — must pass clean.
- [ ] 4. User flashes hardware, kills broker/AP, verifies device renews WiFi
      and resumes publishing once network returns.

## Notes
- Keep `publish()` signature `&[u8]` → `()` (no API change for callers).
- MQTT→wifi coupling is one `pub fn` call; acceptable for single-binary crate.
- Do not change QoS (stays AtMostOnce per plan 06).
