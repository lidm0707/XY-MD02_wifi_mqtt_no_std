# Plan 05: Modbus CRC Echo Race Condition Fix

## Tasks
- [x] Replace tight-loop echo drain with timed wait + `quick_drain()`
- [x] Add `ECHO_WAIT_MS` constant (4ms — covers last echo byte arrival at 9600 baud)
- [x] Add `INTER_BYTE_GAP_MS` constant (5ms — inter-frame silence detection)
- [x] Add `quick_drain()` — single-pass FIFO drain without inter-iteration delay
- [x] Add slave ID validation (`rx_buf[0] != SLAVE_ID`) before trusting byte_count
- [x] Add inter-frame gap detection — break on silence after receiving partial bytes
- [x] Track `last_rx` timestamp for gap detection
- [x] `cargo check` passes
- [x] `cargo clippy` passes

## Root Cause

### RS485 TX echo drain race condition (primary)

The old echo drain after `uart.flush()` was a synchronous tight loop:

```rust
loop {
    let n = uart.read_buffered(&mut echo_buf).unwrap_or(0);
    if n == 0 { break; }
}
```

At 9600 baud, `flush()` returns when the TX shift register empties, but the echo
of the last byte arrives ~1.15ms later. The drain loop exits when the FIFO is
momentarily empty between bytes — **before all echo bytes have arrived**. The
remaining echo bytes then pollute the response frame.

Three failure modes observed:
1. **Missing first byte**: echo residue shifts frame, `rx_buf[0]=04` (func code
   misread as slave_id), `rx_buf[2]=01` → byte_count=1 → 6-byte garbage frame
2. **Wrong CRC**: echo residue appended to frame, CRC bytes don't match
3. **Timeout**: drain eats response bytes when sensor responds quickly

### No slave ID validation (secondary)

The parser trusted `rx_buf[2]` as byte_count without checking `rx_buf[0]` against
the expected slave ID. A misaligned frame (echo residue prepended) produced a
garbage byte_count, causing the parser to wait for the wrong number of bytes.

## Fix

### Timed echo wait + single-pass drain
After `flush()`, wait `ECHO_WAIT_MS` (4ms) for all echo bytes to arrive in the
RX FIFO, then drain them in a single pass. This is deterministic — no race
between the drain loop and echo arrival.

### Slave ID early rejection
If `rx_buf[0] != SLAVE_ID`, break immediately instead of assembling a misaligned
frame. This saves a full response timeout on misaligned frames.

### Inter-frame gap detection
If bytes were received and then silence >= `INTER_BYTE_GAP_MS` (5ms), the frame
is complete or truncated. This prevents infinite waits when byte_count is corrupt
and the expected length never matches.

## Timing Analysis (9600 baud)

```
TX (8 bytes):   |======= 8.3ms =======|
Echo:                  |== 8.3ms ==|
                                ^ flush() returns
                                |-- 4ms wait --|
                                                ^ quick_drain (echo gone)
Response:                                              |== 9.4ms ==|
              (sensor waits >= 3.5 char times after request)
```

- 1 byte-time at 9600 baud = 11 bits / 9600 = 1.146ms
- Echo of last TX byte arrives ~1.15ms after flush()
- ECHO_WAIT_MS=4ms gives 2.85ms margin
- Sensor response starts >= 3.6ms after end of request (echo)
- No inter-frame delay after drain — response read starts immediately
