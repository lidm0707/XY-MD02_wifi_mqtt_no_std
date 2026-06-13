# Plan 04: TLS via mbedtls-rs Prebuilt Libs (no RISC-V C compiler)

## Problem
`mbedtls-rs-sys` was forcing an on-the-fly cmake build of the mbedTLS C source.
Apple system clang has no RISC-V backend → build failed at the C compilation
step. espup only installed the Xtensa toolchain (ESP32-C3 is RISC-V).

## Root cause
`mbedtls-rs-sys` ships prebuilt static libraries for `riscv32imc-unknown-none-elf`.
These are reused automatically **only** when the active feature + hook set
matches `DEFAULT_HOOKS` (Sha1/Sha256/Sha512/ExpMod crypto-accel hooks only).

The project enabled `hook-timer` + `hook-wall-clock`, which added `Timer` and
`WallClock` hooks not present in `DEFAULT_HOOKS`. This broke prebuilt validity
→ forced cmake rebuild → needed a RISC-V C compiler → none was available.

## Tasks
- [x] Diagnose: prebuilt libs exist but are rejected due to extra hooks
- [x] Verify prebuilt config has `#undef MBEDTLS_HAVE_TIME` + `#undef MBEDTLS_HAVE_TIME_DATE` (compiled without wall-clock)
- [x] Remove `hook-timer`, `hook-wall-clock`, `embassy-time` from `Cargo.toml`
- [x] Simplify `src/tls.rs`: remove RTC wall-clock, timer hook, `CURRENT_TIME_MS`; keep TRNG + EspAccel
- [x] Remove `LPWR` param from `tls::init()` + call site in `src/bin/main.rs`
- [x] Remove `CURRENT_TIME_MS` from `.cargo.sample/config.toml`
- [x] Add `MQTT_HOSTNAME` to `.cargo/config.toml` (needed for SNI in `mqtt.rs`)
- [x] Generate test self-signed cert `certs/ca.cer` (CN=broker.example.com)
- [x] Update `MQTT_TLS.md` with working approach + trade-off
- [x] `cargo check` passes (no cmake, no C compiler)
- [x] `cargo clippy` passes (zero warnings)

## Trade-off
Cert signature/chain verification: ✅ active (MITM prevented without CA key)
Cert date validity (not-before/not-after): ❌ skipped (no wall-clock)

To restore date validation: `brew install llvm`, re-add `hook-timer` +
`hook-wall-clock`, restore RTC + timer hook code in `src/tls.rs`.

## Before flashing (user action)
1. Replace `certs/ca.cer` with actual broker CA cert (PEM)
2. Set `MQTT_HOSTNAME` in `.cargo/config.toml` to match cert CN/SAN
3. Set `MQTT_HOST` to broker IP, `MQTT_PORT = "8883"`
4. `cargo run`
