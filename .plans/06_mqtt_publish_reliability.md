# Plan: MQTT Publish Reliability

## Goal
Eliminate intermittent data loss to broker. Device publishes QoS 0 every 2s;
currently some samples never arrive when WiFi blips or the TCP socket dies silently.

## Root Causes (from analysis)
1. `QoS::AtMostOnce` + no retry — any transient publish/drive failure = data gone.
2. `let _ = self.session.drive().await;` in `publish()` swallows the real error
   (QoS 0 publish() returns immediately; failure surfaces in drive()).
3. `ensure_connected()` trusts `is_connected()` which is stale until drive() runs.
4. `socket.set_timeout(None)` — half-open TCP never times out.

## Tasks
- [x] 0. Add `PUBLISH_MAX_RETRIES` and `TCP_TIMEOUT_SECS` consts (no hard-coded values).
- [x] 1. Add TCP socket timeout (`set_timeout(Some(...))`) in `connect()` so half-open sockets die and trigger reconnect.
- [x] 2. Add publish-retry loop in `src/mqtt.rs`: on Err from publish/drive, call `ensure_connected` and retry up to `PUBLISH_MAX_RETRIES`.
- [x] 3. `cargo check && cargo clippy` — must pass clean.
- [ ] 4. User flashes hardware and verifies broker logs show no offset gaps across a WiFi blip.

## Notes
- Keep changes minimal — only `src/mqtt.rs`. No main.rs API change (publish signature stays `&[u8]`).
- Do NOT bump to QoS 1 (would change broker subscription semantics + add ACK latency). QoS 0 + retry is the lean fix.
- Existing `.plans/mqtt_connection_issue.md` is a resolved issue (port/protocol), unrelated.
- `src/wifi.rs` has a trivial uncommitted blank-line change — leave as-is.
