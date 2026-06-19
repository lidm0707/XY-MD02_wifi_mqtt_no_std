# MQTT Connection Failure — Root Cause

## Symptom

Device cannot connect to broker `192.168.1.97`. TCP connects but MQTT handshake fails silently.

## Evidence

| Port | MQTT v3.1.1 CONNECT | MQTT v5 CONNECT |
|------|---------------------|-----------------|
| **1883** | `20 02 00 00` CONNACK OK | No response |
| **1884** | No response | No response |

## Root Cause

```
config.toml:  MQTT_PORT = "1884"     ← broker is NOT here
minimq 0.11:  MQTT v5 (byte 0x05)   ← broker only speaks v3.1.1 (byte 0x04)
```

Two problems compound:

1. **Wrong port** — config points to `1884`, but the actual MQTT broker is on `1883`
2. **Protocol mismatch** — minimq sends MQTT v5 CONNECT, but the broker on 1883 only accepts MQTT v3.1.1 and silently drops v5 packets

## Fix

- **Option A**: Change port 1884 → 1883 + enable MQTT v5 on broker
- **Option B**: Change port 1884 → 1883 + switch to MQTT v3.1.1 client

The broker rejecting v5 is the real blocker. Port alone won't fix it since the broker ignores the v5 protocol byte.
