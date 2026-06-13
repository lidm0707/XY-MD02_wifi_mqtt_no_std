# MQTT over TLS on ESP32-C3 (no_std) with `.cer`

ESP32-C3 connects to an MQTT broker over **TLS**, verifying the broker's `.cer`
CA certificate.

## How it builds without a RISC-V C compiler

`mbedtls-rs-sys` ships **prebuilt static libraries** for
`riscv32imc-unknown-none-elf`. These are reused automatically when the active
feature + hook set matches the prebuilt profile (`tls` + `DEFAULT_HOOKS` =
Sha1/Sha256/Sha512/ExpMod crypto-accel hooks only).

The prebuilt config has `MBEDTLS_HAVE_TIME` and `MBEDTLS_HAVE_TIME_DATE`
**undef'd** — compiled without a wall-clock. So we deliberately do **not**
enable `hook-timer` / `hook-wall-clock`. Enabling either would break prebuilt
validity and force an on-the-fly cmake build of the mbedTLS C source, which
needs a RISC-V-capable C compiler (Apple clang lacks the RISC-V backend).

### Trade-off

| Check | Status |
|---|---|
| CA chain / signature verification | ✅ active — MITM prevented without CA private key |
| SNI (`server_name`) | ✅ active |
| Cert date validity (not-before / not-after) | ❌ skipped (no wall-clock) |

An attacker still cannot impersonate the broker without the CA private key.
Only expired/near-expiry certs go unchecked. Acceptable for most IoT
deployments; revisit if your CA rotation policy demands it.

To restore full date validation later: `brew install llvm` (provides clang
with a RISC-V backend), then re-add `hook-timer` + `hook-wall-clock` to
`Cargo.toml` and restore the RTC wall-clock + timer hook code in `src/tls.rs`.

## Architecture

```
embassy TcpSocket → mbedtls-rs Session (handshake + verify .cer) → minimq Session
```

`mbedtls_rs::Session` implements `embedded_io_async::{Read, Write}` (= minimq's
`Io` trait), so it slots into `mqtt.rs` without changing minimq.

## Cert loading (`src/mqtt.rs`)

Embedded at compile time via `include_str!`, wrapped in `Certificate`, passed
to `ClientSessionConfig`:

```rust
const CA_PEM: &CStr = concat!(include_str!("../certs/ca.cer"), "\0");
ClientSessionConfig {
    ca_chain: Some(Certificate::new(X509::PEM(CA_PEM)).unwrap()),
    server_name: Some(SERVER_NAME), // MQTT_HOSTNAME, must match cert CN/SAN
    ..ClientSessionConfig::new()
}
```

If your `.cer` is DER (binary), switch to `include_bytes!` + `X509::DER`.

## TLS init (`src/tls.rs`)

Sets up only what the prebuilt libs expect:
- **TRNG** (`TrngSource` → `Trng`) — TLS entropy
- **EspAccel** (SHA + RSA hardware crypto) — leaked into static memory

No RTC, no wall-clock, no timer hooks.

## Setup

1. **Place broker CA cert** at `certs/ca.cer` (PEM — starts with
   `-----BEGIN CERTIFICATE-----`).
2. **`.cargo/config.toml`** (copy from `.cargo.sample/`):
   - `MQTT_PORT = "8883"`
   - `MQTT_HOSTNAME` = hostname matching the broker cert's CN/SAN
   - `MQTT_HOST` = broker IP
3. `cargo run` (or `espflash flash --monitor`)
4. Watch serial for `mqtt: tcp connected, starting TLS handshake` then
   `mqtt: session Connected`.

## mbedtls-rs features (`Cargo.toml`)

```toml
mbedtls-rs = { git = "https://github.com/esp-rs/mbedtls-rs", default-features = false, features = [
    "tls", "esp32c3", "defmt",
] }
```

Do **not** add `hook-timer` / `hook-wall-clock` / `embassy-time` — they force
a C rebuild.

## Costs

- Flash: ~+40–60 KB
- Heap: bumped to 128 KB in `src/wifi.rs`
- `esp-hal` opt-level must be `3` (HW crypto accel breaks under `s`/`z`).
